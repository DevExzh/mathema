//! Checks the construct × destination loss matrix in `docs/fidelity.md`.
//!
//! Every row of the document's table is listed here with its representative
//! input. The test reads the table and requires it to state exactly what
//! [`ROWS`] states, row for row. It then converts each input to every
//! destination, reads the output back with Mathema's reader for that format,
//! and checks the cell against what happened:
//!
//! - **kept**: no writer diagnostic, and the read-back is the same formula.
//!   With the `render` feature, the read-back renders to the same SVG as the
//!   source (glyphs, positions and paints). The MathML RoundTrip column must
//!   also read back as the same tree, and the Standard column must be the
//!   RoundTrip document with only its private metadata removed.
//! - **approx.**: the quoted writer diagnostic, and the read-back differs.
//! - **dropped**: the quoted writer diagnostic, and a marker of the construct
//!   that the source has is gone from the read-back (or from the output).
//! - **rejected**: the conversion fails with the quoted error.
//! - **read**: the quoted reader diagnostic and no writer diagnostic.
//! - **silent**: no diagnostic at all.
//!
//! A writer change that adds, removes or rewords a loss, or that loses
//! something new without saying so, fails here until the document is updated.

use mathema::{
    Config, ConvertResult, DiagnosticCode, DiagnosticKind, DiagnosticPhase, MathmlOptions,
    from_latex_with, from_mathml_with, from_mtef_bytes_with,
};

/// The destination columns of the matrix, in document order.
const COLUMNS: [&str; 6] = [
    "LaTeX",
    "MathML RoundTrip",
    "MathML Standard",
    "OMML",
    "MTEF",
    "UnicodeMath",
];
const LATEX: usize = 0;
const ROUND_TRIP: usize = 1;
const STANDARD: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Kept,
    Approx,
    Dropped,
    Rejected,
    Read,
    Silent,
    NotApplicable,
}

impl State {
    fn from_word(word: &str) -> Option<Self> {
        Some(match word {
            "kept" => Self::Kept,
            "approx." => Self::Approx,
            "dropped" => Self::Dropped,
            "rejected" => Self::Rejected,
            "read" => Self::Read,
            "silent" => Self::Silent,
            "n/a" => Self::NotApplicable,
            _ => return None,
        })
    }
}

/// What shows that a dropped construct is gone.
#[derive(Clone, Copy, Debug)]
enum Gone {
    /// Text in the source's canonical form (RoundTrip MathML and LaTeX) that
    /// the read-back's canonical form does not have.
    Canonical(&'static str),
    /// Text in the RoundTrip MathML output that this column's output does
    /// not have (for metadata the reader does not keep in either case).
    Output(&'static str),
}

/// What a cell is checked against.
#[derive(Clone, Copy, Debug)]
enum Evidence {
    /// A writer diagnostic whose message contains the text.
    Write(&'static str),
    /// A writer diagnostic whose message contains the text, and a marker
    /// that is gone.
    WriteGone(&'static str, Gone),
    /// A reader record with this code whose message contains the text.
    Read(DiagnosticCode, &'static str),
    /// An error whose message contains the text.
    Error(&'static str),
    /// Nothing beyond the state.
    None,
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    state: State,
    evidence: Evidence,
}

const K: Cell = Cell {
    state: State::Kept,
    evidence: Evidence::None,
};
const NA: Cell = Cell {
    state: State::NotApplicable,
    evidence: Evidence::None,
};
const SILENT: Cell = Cell {
    state: State::Silent,
    evidence: Evidence::None,
};

const fn approx(message: &'static str) -> Cell {
    Cell {
        state: State::Approx,
        evidence: Evidence::Write(message),
    }
}

/// Dropped: the diagnostic, and `marker` gone from the read-back's canonical
/// form.
const fn dropped(message: &'static str, marker: &'static str) -> Cell {
    Cell {
        state: State::Dropped,
        evidence: Evidence::WriteGone(message, Gone::Canonical(marker)),
    }
}

/// Dropped: the diagnostic, and `marker` of the RoundTrip output gone from
/// this column's output.
const fn dropped_output(message: &'static str, marker: &'static str) -> Cell {
    Cell {
        state: State::Dropped,
        evidence: Evidence::WriteGone(message, Gone::Output(marker)),
    }
}

const fn rejected(message: &'static str) -> Cell {
    Cell {
        state: State::Rejected,
        evidence: Evidence::Error(message),
    }
}

const fn read(code: DiagnosticCode, message: &'static str) -> Cell {
    Cell {
        state: State::Read,
        evidence: Evidence::Read(code, message),
    }
}

/// Approximated, reported only by the reader (an undefined command).
const fn approx_read(code: DiagnosticCode, message: &'static str) -> Cell {
    Cell {
        state: State::Approx,
        evidence: Evidence::Read(code, message),
    }
}

#[derive(Clone, Copy, Debug)]
enum Source {
    Latex(&'static str),
    /// LaTeX read with `Config::function_intent`.
    LatexIntent(&'static str),
    Mathml(&'static str),
    Mtef(&'static [u8]),
}

struct Row {
    construct: &'static str,
    source: Source,
    cells: [Cell; 6],
}

const INTERPRETATION: DiagnosticCode = DiagnosticCode::ReaderInterpretation;
const UNDEFINED: DiagnosticCode = DiagnosticCode::UndefinedCommand;

/// An MTEF 5 equation whose character `x` carries a positional nudge.
const NUDGED_MTEF: &[u8] = &[
    5, 1, 0, 6, 0, b'D', b'S', b'M', b'T', b'6', 0, 0, 0x0A, 0x01, 0x08, 129, 127, 0x02, 0, 131,
    b'x', 0, 0, 0,
];

const fn all(cell: Cell) -> [Cell; 6] {
    [cell; 6]
}

const STYLE_SWITCH: &str = "does not preserve math style or size switches";
const ATOM_CLASS: &str = "does not preserve the math atom spacing class";
const RAISEBOX: &str = "does not preserve the \\raisebox shift";
const FROZEN_LIMITS: &str = "n-ary limits do not move with the style";

#[rustfmt::skip]
const ROWS: &[Row] = &[
    // ── Colour ──
    Row { construct: "Text colour", source: Source::Latex(r"\color{red}{x}"),
        cells: [K, K, K, dropped("run color needs host run properties", "red"), K, K] },
    Row { construct: "Colour with partial alpha", source: Source::Latex(r"\textcolor{#ff000080}{x}"),
        cells: [K, K, approx("cannot represent partial alpha"), approx("does not preserve alpha"),
            approx("cannot represent color alpha"), K] },
    Row { construct: "Unrecognized colour value", source: Source::Latex(r"\color{not a color}x"),
        cells: [K, dropped("unsupported mathcolor", "not a color"), dropped("unsupported mathcolor", "not a color"),
            dropped("could not resolve the color value", "not a color"),
            dropped("colour value could not be resolved", "not a color"),
            dropped("the color not a color was dropped", "not a color")] },
    Row { construct: "Box background and border colour", source: Source::Latex(r"\colorbox{yellow}{$x$}"),
        cells: [K, K, K, dropped("boxes have no background or border color", "yellow"),
            dropped("cannot represent box colours", "yellow"), dropped("drops background/border color", "yellow")] },
    // ── Fonts and variants ──
    Row { construct: "Math alphabets", source: Source::Latex(r"\mathfrak{A}+\mathbb{R}+\mathcal{C}"),
        cells: [K, K, K, K, approx("no equivalent of this math alphabet"), K] },
    Row { construct: "Sans-serif alphabet", source: Source::Latex(r"\mathsf{x}"),
        cells: [K, K, K, K, approx("no equivalent of this math alphabet"), SILENT] },
    Row { construct: "Upright identifier", source: Source::Latex(r"\mathrm{d}x"),
        cells: [K, K, K, K, K, approx("cannot represent an upright math alphabet")] },
    Row { construct: "Bold or italic text", source: Source::Latex(r"\text{\textbf{bold}}"),
        cells: [K, K, K, dropped("bold or italic normal text needs host run properties", "\\textbf"), K,
            dropped("has no bold (\\textbf) text", "\\textbf")] },
    Row { construct: "Mixed text styles", source: Source::Latex(r"\text{\textit{it}-\textbf{bf}}"),
        cells: [K, K, K, dropped("bold or italic normal text needs host run properties", "\\textbf"),
            approx("text has no font style of its own"), dropped("has no bold (\\textbf) text", "\\textbf")] },
    Row { construct: "Monospace text", source: Source::Latex(r"\texttt{code}"),
        cells: [K, K, K, approx("cannot carry the Monospace math style"),
            approx("text has no font family"), dropped("has no monospace (\\texttt) text", "\\texttt")] },
    Row { construct: "LaTeX size switch", source: Source::Latex(r"{\large x}"),
        cells: [K, K, K, dropped(STYLE_SWITCH, "\\large"),
            dropped("size switches are not written", "\\large"), dropped("has no font sizes", "\\large")] },
    Row { construct: "Absolute font size", source: Source::Mathml(r#"<math><mstyle mathsize="13pt"><mi>x</mi></mstyle></math>"#),
        cells: [dropped("font sizes were dropped", "mathsize"), K, K,
            dropped("font sizes need host run properties", "mathsize"), K, dropped("has no font sizes", "mathsize")] },
    // ── Math style ──
    Row { construct: "Math style switch", source: Source::Latex(r"\displaystyle\frac12"),
        cells: [K, K, K, dropped(STYLE_SWITCH, "\\displaystyle"),
            approx("their math style was applied to following content"), dropped("has no math style switch", "\\displaystyle")] },
    Row { construct: "Style choice", source: Source::Latex(r"\mathchoice{a}{b}{c}{d}"),
        cells: [K, approx("keeps only the applicable branch"), approx("keeps only the applicable branch"),
            approx("keeps only the applicable style branch"), approx("cannot represent a style choice"),
            approx("keeps only the branch of \\mathchoice")] },
    Row { construct: "Inline mode", source: Source::Mathml(r#"<math display="inline"><mfrac><mi>a</mi><mi>b</mi></mfrac></math>"#),
        cells: [SILENT, K, K, SILENT, K, K] },
    Row { construct: "Display mode", source: Source::Mathml(r#"<math display="block"><mfrac><mi>a</mi><mi>b</mi></mfrac></math>"#),
        cells: [K, K, K, K, K, SILENT] },
    // ── Environments ──
    Row { construct: "Array rules", source: Source::Latex(r"\begin{array}{cc}a&b\\\hline c&d\end{array}"),
        cells: [K, K, K, dropped("does not preserve array row stretch or rules", "\\hline"), K,
            dropped("omits table rules", "\\hline")] },
    Row { construct: "Mixed column alignment", source: Source::Latex(r"\begin{array}{@{}rl@{}}a&=b\\c&=d\end{array}"),
        cells: [K, K, K, K, approx("uses the first column's alignment"), approx("centers table columns")] },
    Row { construct: "Row spacing", source: Source::Latex(r"\begin{gathered}a\\b\end{gathered}"),
        cells: [K, K, dropped_output("removed 1 private round-trip attribute", "data-mathema-jot"),
            dropped(STYLE_SWITCH, "gathered"), approx("MTEF has no row spacing"), approx("has no row spacing")] },
    Row { construct: "Script-style cells", source: Source::Latex(r"\begin{smallmatrix}a&b\\c&d\end{smallmatrix}"),
        cells: [K, K, K, dropped(STYLE_SWITCH, "smallmatrix"),
            approx("their math style was applied to following content"), dropped("has no style for the cells", "smallmatrix")] },
    Row { construct: "Line break", source: Source::Latex(r"a\\b"),
        cells: [K, K, K, dropped("does not preserve line breaks", "linebreak"), dropped("line break inside a line", "linebreak"),
            dropped("has no line break outside an equation array", "linebreak")] },
    // ── Tags and labels ──
    Row { construct: "Equation tag", source: Source::Latex(r"x\tag{1}"),
        cells: all(read(INTERPRETATION, "\\tag equation metadata was dropped")) },
    Row { construct: "Equation label", source: Source::Latex(r"x\label{eq:a}"),
        cells: all(read(INTERPRETATION, "\\label equation metadata was dropped")) },
    Row { construct: "MathML labelled row", source: Source::Mathml(r"<math><mtable><mlabeledtr><mtd><mtext>(1)</mtext></mtd><mtd><mi>x</mi></mtd></mlabeledtr></mtable></math>"),
        cells: all(read(INTERPRETATION, "mlabeledtr labels are not represented")) },
    // ── N-ary operators and limits ──
    Row { construct: "N-ary limits", source: Source::Latex(r"\sum_{i=1}^n x_i+\int_a^b f+\int\limits_a^b g"),
        cells: [K, K, K, K, K, K] },
    Row { construct: "Inline n-ary limits", source: Source::Mathml(r#"<math display="inline"><munderover><mo>∑</mo><mi>k</mi><mi>m</mi></munderover><mi>x</mi></math>"#),
        cells: [K, K, K, K, K, K] },
    Row { construct: "Movable integral limits", source: Source::Mathml(r#"<math><munderover><mo movablelimits="true">∫</mo><mi>a</mi><mi>b</mi></munderover></math>"#),
        cells: [K, K, K, approx(FROZEN_LIMITS), approx(FROZEN_LIMITS),
            approx("uses scripts for movable bounds")] },
    Row { construct: "Empty limit", source: Source::Latex(r"\sum_{}x"),
        cells: [K, K, K, K, K, K] },
    Row { construct: "Empty script beside an operator", source: Source::Latex(r"\max\nolimits_{}x"),
        cells: [K, K, K, K, dropped("does not keep empty scripts", "_{}"), K] },
    // ── Accents ──
    Row { construct: "Accents", source: Source::Latex(r"\hat{x}+\vec{v}+\bar{y}+\dot{z}"),
        cells: [K, K, K, K, K, K] },
    Row { construct: "Other accents", source: Source::Latex(r"\check{x}+\acute{y}+\grave{z}"),
        cells: [K, K, K, K, approx("no template for this accent"), K] },
    Row { construct: "Wide accent", source: Source::Latex(r"\widehat{xyz}"),
        cells: [K, K, K, approx("the wide-accent flag is not kept"), K, approx("has no wide accent")] },
    Row { construct: "Accent below", source: Source::Latex(r"\utilde{x}"),
        cells: [K, K, K, approx("a below accent was written as a group character"), K, K] },
    Row { construct: "Ring accent", source: Source::Latex(r"\mathring{A}"),
        cells: [K, K, K, K, approx("no template for this accent"), K] },
    Row { construct: "Labelled brace", source: Source::Latex(r"\overbrace{abc}^{n}"),
        cells: [K, K, K, approx("no fixed over/under script for general content"), K, K] },
    // ── Fractions and delimiters ──
    Row { construct: "Continued fraction", source: Source::Latex(r"\cfrac{1}{2}"),
        cells: [K, K, K, approx("no display-style fraction"), approx("continued-fraction strut"),
            approx("has no continued fraction")] },
    Row { construct: "Fraction rule thickness", source: Source::Latex(r"\genfrac{}{}{2pt}{}{a}{b}"),
        cells: [K, K, K, approx("no fraction rule thickness"), approx("no fraction rule thickness"),
            approx("no fraction rule thickness")] },
    Row { construct: "Binomial", source: Source::Latex(r"\binom{n}{k}"),
        cells: [K, K, K, K, approx("no fraction without a bar"), K] },
    Row { construct: "Sized delimiters", source: Source::Latex(r"\bigl(x\bigr)"),
        cells: [K, K, K, dropped("does not preserve the \\scalebox factor", "\\bigl"),
            dropped("cannot represent scaling", "\\bigl"), K] },
    Row { construct: "Middle delimiter", source: Source::Latex(r"\left(x\middle/y\right)"),
        cells: [K, K, K, K, approx("middle delimiter outside a Dirac bracket"), K] },
    // ── Spacing and boxes ──
    Row { construct: "Positive space", source: Source::Latex(r"a\,b\;c\quad d\qquad e"),
        cells: [K, K, K, K, K, K] },
    Row { construct: "Other space widths", source: Source::Latex(r"a\ b\hspace{1cm}c\kern2pt d"),
        cells: [K, K, K, approx("has no exact Unicode space"), approx("rounded to its spaces"),
            approx("bounded approximation")] },
    Row { construct: "Negative space", source: Source::Latex(r"a\!b"),
        cells: [K, K, K, dropped("cannot represent negative space", "\\!"), dropped("has no negative space", "\\!"),
            approx("bounded approximation")] },
    Row { construct: "Atom spacing class", source: Source::Latex(r"a\mathrel{x}b"),
        cells: [K, dropped(ATOM_CLASS, "\\mathrel"), dropped(ATOM_CLASS, "\\mathrel"), dropped(ATOM_CLASS, "\\mathrel"),
            dropped("does not keep math atom classes", "\\mathrel"), dropped(ATOM_CLASS, "\\mathrel")] },
    Row { construct: "Raised box", source: Source::Latex(r"\raisebox{1em}{$x$}"),
        cells: [K, dropped(RAISEBOX, "\\raisebox"), dropped(RAISEBOX, "\\raisebox"), dropped(RAISEBOX, "\\raisebox"),
            dropped("cannot represent a raised or lowered box", "\\raisebox"), dropped(RAISEBOX, "\\raisebox")] },
    Row { construct: "Phantom", source: Source::Latex(r"\phantom{x}y"),
        cells: [K, K, K, K, dropped("cannot represent a phantom", "\\phantom"), K] },
    Row { construct: "Rule", source: Source::Latex(r"\rule{1em}{1pt}"),
        cells: [K, K, K, approx("written as a space"), dropped("cannot represent a rule", "\\rule"),
            dropped("cannot represent a rule", "\\rule")] },
    Row { construct: "Horizontal strike", source: Source::Latex(r"\sout{x}"),
        cells: [approx("a horizontal strike has no cancel-package command"), K, K, K, K, K] },
    Row { construct: "Frame and diagonal strike", source: Source::Latex(r"\boxed{x}+\cancel{y}"),
        cells: [K, K, K, K, K, approx("its frame and padding are the reader's")] },
    // ── Commands ──
    Row { construct: "Operator name", source: Source::Latex(r"\operatorname{foo} x"),
        cells: [K, K, K, approx("no operator-name object"), K, approx("no spelling of the operator name")] },
    Row { construct: "Undefined command", source: Source::Latex(r"\foo{x}"),
        cells: [approx_read(UNDEFINED, "undefined control sequence \\foo"), K, K,
            approx_read(UNDEFINED, "undefined control sequence \\foo"),
            approx("an undefined LaTeX command was written as plain text"),
            approx("loses its command identity")] },
    // ── Intent and metadata ──
    Row { construct: "Function intent", source: Source::LatexIntent(r"\operatorname{foo} x"),
        cells: [NA, K, dropped_output("Config::function_intent was ignored", "intent="), NA, NA, NA] },
    Row { construct: "MathML intent on input", source: Source::Mathml(r#"<math><mi intent="velocity">v</mi></math>"#),
        cells: all(SILENT) },
    Row { construct: "MathML round-trip metadata", source: Source::Latex(r"\begin{matrix}a&b\end{matrix}"),
        cells: [NA, K, dropped_output("removed 1 private round-trip attribute", "data-mathema"), NA, NA, NA] },
    Row { construct: "Hyperlink", source: Source::Latex(r"\href{https://example.com}{x}"),
        cells: all(read(INTERPRETATION, "\\href target URL was dropped")) },
    // ── Characters ──
    Row { construct: "Characters outside the BMP", source: Source::Latex(r"\Bbbk+😀"),
        cells: [K, K, K, K, rejected("cannot be written in MTEF, whose character values have 16 bits"), K] },
    // ── MathType ──
    Row { construct: "MathType nudge", source: Source::Mtef(NUDGED_MTEF),
        cells: all(read(INTERPRETATION, "MTEF positional nudge metadata was dropped")) },
    // ── MathML input ──
    Row { construct: "Content MathML", source: Source::Mathml(r"<math><apply><plus/><ci>a</ci><cn>2</cn></apply></math>"),
        cells: all(SILENT) },
    Row { construct: "Content MathML symbol", source: Source::Mathml(r#"<math><csymbol cd="foo">f</csymbol></math>"#),
        cells: all(read(INTERPRETATION, "<csymbol> operator identity was lowered")) },
    Row { construct: "MathML annotation", source: Source::Mathml(r#"<math><semantics><mi>x</mi><annotation encoding="application/x-tex">x</annotation></semantics></math>"#),
        cells: all(read(INTERPRETATION, "annotation was dropped")) },
    Row { construct: "MathML action", source: Source::Mathml(r#"<math><maction actiontype="toggle"><mi>x</mi><mi>y</mi></maction></math>"#),
        cells: all(read(INTERPRETATION, "maction alternate content and interactivity were dropped")) },
];

fn config(source: Source) -> Config {
    Config::default().with_function_intent(matches!(source, Source::LatexIntent(_)))
}

fn parse(source: Source) -> ConvertResult {
    let config = config(source);
    match source {
        Source::Latex(input) | Source::LatexIntent(input) => from_latex_with(input, &config),
        Source::Mathml(input) => from_mathml_with(input, &config),
        Source::Mtef(bytes) => from_mtef_bytes_with(bytes, &config),
    }
    .unwrap_or_else(|error| panic!("{source:?} does not read: {error}"))
}

struct Record {
    phase: DiagnosticPhase,
    code: DiagnosticCode,
    message: String,
}

/// The output and every diagnostic of converting `result` to `column`.
fn convert(result: &ConvertResult, column: usize) -> Result<(String, Vec<Record>), String> {
    let mut records: Vec<Record> = result
        .diagnostic_records()
        .into_iter()
        .map(|record| Record {
            phase: record.phase,
            code: record.code,
            message: record.message,
        })
        .collect();
    let written = match column {
        0 => result.to_latex_with_diagnostics(),
        1 => result.to_mathml_with_diagnostics(),
        2 => result.to_mathml_with_options_and_diagnostics(&MathmlOptions::standard()),
        3 => result.to_omml_with_diagnostics(),
        4 => result.to_mtef_with_diagnostics(),
        5 => result.to_unicode_math_with_diagnostics(),
        _ => unreachable!(),
    };
    let (output, diagnostics) = written.map_err(|error| error.to_string())?;
    records.extend(diagnostics.into_iter().map(|diagnostic| Record {
        phase: DiagnosticPhase::Write,
        code: DiagnosticCode::TargetLoss,
        message: diagnostic.message,
    }));
    Ok((output, records))
}

/// Read a destination's output back with the reader for its format.
fn read_back(column: usize, output: &str) -> Result<ConvertResult, String> {
    let config = Config::default();
    match column {
        0 => mathema::from_latex_with(output, &config),
        1 | 2 => mathema::from_mathml_with(output, &config),
        3 => mathema::from_omml_with(output, &config),
        4 => mathema::from_mtef_with(output, &config),
        5 => mathema::from_unicode_math_with(output, &config),
        _ => unreachable!(),
    }
    .map_err(|error| error.to_string())
}

/// RoundTrip MathML without the display mode (the "Display mode" row checks
/// that), then the LaTeX. MathML keeps what LaTeX spells as notation, and
/// LaTeX keeps what MathML has no markup for, such as `\jot`.
fn canonical(result: &ConvertResult) -> String {
    let config = Config::default();
    let mathml = result
        .to_mathml_with(&config)
        .unwrap()
        .replace(r#" display="block""#, "")
        .replace(r#" display="inline""#, "");
    format!("{mathml}\n{}", result.to_latex_with(&config).unwrap())
}

fn is_block(result: &ConvertResult) -> bool {
    result.expr().display == mathema::ast::DisplayStyle::Block
}

/// The standalone SVG of `result` in the display mode of the source, without
/// the source metadata.
#[cfg(feature = "render")]
fn picture(result: &ConvertResult, block: bool) -> String {
    let render = mathema::RenderOptions::default().with_display_mode(block);
    let options = mathema::SvgOptions::new(render).with_source_metadata(false);
    let svg = result.to_svg_with_svg_options(&options).unwrap();
    // A named colour reads back from some formats as its RGB value, which
    // paints the same.
    [("red", "#ff0000"), ("yellow", "#ffff00")]
        .iter()
        .fold(svg, |svg, (name, rgb)| {
            svg.replace(&format!("=\"{name}\""), &format!("=\"{rgb}\""))
        })
}

/// Whether the read-back draws what the source draws.
#[cfg(feature = "render")]
fn same_picture(source: &ConvertResult, back: &ConvertResult) -> bool {
    let block = is_block(source);
    picture(source, block) == picture(back, block)
}

#[cfg(not(feature = "render"))]
fn same_picture(_: &ConvertResult, _: &ConvertResult) -> bool {
    true
}

/// The RoundTrip document with its private metadata removed, as the
/// standard profile promises to write it.
fn without_private_metadata(round_trip: &str) -> String {
    let mut out = String::with_capacity(round_trip.len());
    let mut rest = round_trip;
    while let Some(at) = rest.find(" data-") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let end = after
            .find('"')
            .and_then(|open| after[open + 1..].find('"').map(|close| open + close + 2))
            .expect("a quoted attribute value");
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// Whether a writer diagnostic says something was lost. The standard
/// profile's note that it removed private metadata is the profile working as
/// documented: a kept Standard cell may carry it, and the "MathML round-trip
/// metadata" row checks it.
fn reports_loss(record: &Record, column: usize) -> bool {
    record.phase == DiagnosticPhase::Write
        && !(column == STANDARD && record.message.contains("private round-trip attribute"))
}

fn check(column: usize, cell: Cell, result: &ConvertResult) -> Result<(), String> {
    let converted = convert(result, column);
    if cell.state == State::NotApplicable {
        return Ok(());
    }
    if let Evidence::Error(message) = cell.evidence {
        return match converted {
            Err(error) if error.contains(message) => Ok(()),
            Err(error) => Err(format!("fails with {error}")),
            Ok(_) => Err("converted, but the matrix says rejected".into()),
        };
    }
    let (output, records) = converted?;
    let messages: Vec<_> = records
        .iter()
        .map(|record| format!("{:?}: {}", record.phase, record.message))
        .collect();
    let has_write = |message: &str| {
        records.iter().any(|record| {
            record.phase == DiagnosticPhase::Write && record.message.contains(message)
        })
    };
    let lossy = records.iter().any(|record| reports_loss(record, column));
    match (cell.state, cell.evidence) {
        (State::Silent, _) => {
            return if records.is_empty() {
                Ok(())
            } else {
                Err(format!("the matrix says silent, but {messages:?}"))
            };
        },
        (State::Read, Evidence::Read(code, message)) => {
            let found = records.iter().any(|record| {
                record.phase == DiagnosticPhase::Read
                    && record.code == code
                    && record.message.contains(message)
            });
            if !found {
                return Err(format!(
                    "no {code:?} reader record contains {message:?}: {messages:?}"
                ));
            }
            // Lost before writing: no writer can report it again.
            return if lossy {
                Err(format!("a read loss with writer diagnostics: {messages:?}"))
            } else {
                Ok(())
            };
        },
        (State::Kept, _) if lossy => {
            return Err(format!("the matrix says kept, but {messages:?}"));
        },
        (
            State::Approx | State::Dropped,
            Evidence::Write(message) | Evidence::WriteGone(message, _),
        ) if !has_write(message) => {
            return Err(format!(
                "no writer diagnostic contains {message:?}: {messages:?}"
            ));
        },
        _ => {},
    }
    let back =
        read_back(column, &output).map_err(|error| format!("does not read back: {error}"))?;
    let (source_form, back_form) = (canonical(result), canonical(&back));
    match (cell.state, cell.evidence) {
        (State::Kept, _) => {
            if column == STANDARD {
                let (round_trip, _) = convert(result, ROUND_TRIP)?;
                let expected = without_private_metadata(&round_trip);
                if standard_form(&output) != standard_form(&expected) {
                    return Err(format!(
                        "Standard is not RoundTrip without its private metadata:\n  {output}\n  {expected}"
                    ));
                }
                // What it removed, it reports (at Info level).
                let noted = has_write("private round-trip attribute");
                if (expected != round_trip) != noted {
                    return Err(format!(
                        "removed metadata and its note disagree: {messages:?}"
                    ));
                }
                return Ok(());
            }
            if !same_picture(result, &back) {
                return Err(format!("reads back drawn differently:\n  {back_form}"));
            }
            // Mathema's own formats read back as the same MathML tree.
            let mathml = |form: &str| form.lines().next().unwrap_or_default().to_owned();
            if (column == ROUND_TRIP || column == LATEX)
                && mathml(&source_form) != mathml(&back_form)
            {
                return Err(format!(
                    "reads back as another tree:\n  {source_form}\n  {back_form}"
                ));
            }
            Ok(())
        },
        (State::Approx, Evidence::Read(code, message)) => {
            if records.iter().any(|record| {
                record.phase == DiagnosticPhase::Read
                    && record.code == code
                    && record.message.contains(message)
            }) {
                Ok(())
            } else {
                Err(format!(
                    "no {code:?} reader record contains {message:?}: {messages:?}"
                ))
            }
        },
        (State::Dropped, Evidence::WriteGone(_, Gone::Canonical(marker))) => {
            if !source_form.contains(marker) {
                Err(format!("the source has no {marker:?}:\n  {source_form}"))
            } else if back_form.contains(marker) {
                Err(format!("{marker:?} is still there:\n  {back_form}"))
            } else {
                Ok(())
            }
        },
        (State::Dropped, Evidence::WriteGone(_, Gone::Output(marker))) => {
            let (round_trip, _) = convert(result, ROUND_TRIP)?;
            if !round_trip.contains(marker) {
                Err(format!(
                    "the RoundTrip output has no {marker:?}: {round_trip}"
                ))
            } else if output.contains(marker) {
                Err(format!("{marker:?} is still in the output: {output}"))
            } else {
                Ok(())
            }
        },
        (State::Dropped, _) => Err("a dropped cell needs a marker".into()),
        _ => Ok(()),
    }
}

/// The standard profile moves a table's `scriptlevel` into an `mstyle`
/// around it, where MathML 3 allows it; undo that to compare.
fn standard_form(mathml: &str) -> String {
    let mut text = mathml.to_owned();
    while let Some(at) = text.find(r#"<mstyle scriptlevel=""#) {
        let level_end = at + r#"<mstyle scriptlevel=""#.len();
        let close = level_end + text[level_end..].find('"').unwrap();
        let level = text[level_end..close].to_owned();
        let Some(table) = text[close..].strip_prefix("\"><mtable") else {
            break;
        };
        let _ = table;
        text.replace_range(at..close + 2, "");
        let table_at = at + "<mtable".len();
        text.insert_str(table_at, &format!(r#" scriptlevel="{level}""#));
        if let Some(end) = text.find("</mtable></mstyle>") {
            text.replace_range(end.."</mtable></mstyle>".len() + end, "</mtable>");
        }
    }
    text
}

#[test]
fn every_cell_of_the_matrix_holds() {
    let mut failures = Vec::new();
    for row in ROWS {
        let result = parse(row.source);
        for (column, &cell) in row.cells.iter().enumerate() {
            if let Err(why) = check(column, cell, &result) {
                failures.push(format!("{} → {}: {why}", row.construct, COLUMNS[column]));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Whether each destination reads back inline (`[0]`) and display (`[1]`)
/// math in the same mode. Only MathML says which it is; the other formats
/// leave it to the host document.
const DISPLAY_KEPT: [[bool; 6]; 2] = [
    [false, true, true, false, true, true],
    [true, true, true, true, true, false],
];

#[test]
fn display_mode_is_kept_only_where_the_matrix_says() {
    for (source, block) in [
        (
            r#"<math display="inline"><mfrac><mi>a</mi><mi>b</mi></mfrac></math>"#,
            false,
        ),
        (
            r#"<math display="block"><mfrac><mi>a</mi><mi>b</mi></mfrac></math>"#,
            true,
        ),
    ] {
        let result = from_mathml_with(source, &Config::default()).unwrap();
        assert_eq!(is_block(&result), block);
        // LaTeX and OMML read back as display math, UnicodeMath as inline;
        // only MathML says which it is.
        let kept: Vec<bool> = (0..6)
            .map(|column| {
                let (output, _) = convert(&result, column).unwrap();
                is_block(&read_back(column, &output).unwrap()) == block
            })
            .collect();
        let expected = DISPLAY_KEPT[usize::from(block)];
        assert_eq!(kept, expected, "{source}");
    }
}

#[test]
fn function_intent_is_written_only_by_the_round_trip_profile() {
    let result = parse(Source::LatexIntent(r"\operatorname{foo} x"));
    let (round_trip, _) = convert(&result, ROUND_TRIP).unwrap();
    assert!(round_trip.contains("intent="), "{round_trip}");
    let (standard, _) = convert(&result, STANDARD).unwrap();
    assert!(!standard.contains("intent="), "{standard}");
}

#[test]
fn silent_rows_change_the_output() {
    // MathML `intent` other than the writer's own application is not read.
    let result = parse(Source::Mathml(
        r#"<math><mi intent="velocity">v</mi></math>"#,
    ));
    let (mathml, _) = convert(&result, ROUND_TRIP).unwrap();
    assert!(!mathml.contains("intent"), "{mathml}");
    // Content MathML is lowered to Presentation and never written back.
    let result = parse(Source::Mathml(
        r"<math><apply><plus/><ci>a</ci><cn>2</cn></apply></math>",
    ));
    let (mathml, _) = convert(&result, ROUND_TRIP).unwrap();
    assert!(!mathml.contains("<apply>"), "{mathml}");
    assert!(mathml.contains("<mo>+</mo>"), "{mathml}");
}

/// The rows of the matrix in `docs/fidelity.md`, as (construct, states).
fn document_rows() -> Vec<(String, Vec<State>)> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/fidelity.md");
    let text = std::fs::read_to_string(path).expect("docs/fidelity.md exists");
    let start = text
        .find("<!-- fidelity-matrix:start -->")
        .expect("matrix start marker");
    let end = text
        .find("<!-- fidelity-matrix:end -->")
        .expect("matrix end marker");
    let mut rows = Vec::new();
    for line in text[start..end].lines() {
        let Some(line) = line.strip_prefix('|') else {
            continue;
        };
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        // Construct, example, six columns, and the empty cell after the last bar.
        assert_eq!(cells.len(), 9, "malformed matrix row: |{line}");
        if cells[0] == "Construct" || cells[0].starts_with("---") {
            continue;
        }
        if cells[2..8].iter().all(|cell| cell.is_empty()) {
            // A group heading such as `| **Colour** | | … |`.
            continue;
        }
        let states = cells[2..8]
            .iter()
            .map(|cell| {
                let word = cell
                    .split(|c: char| c.is_whitespace() || c == '<')
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches(|c: char| !c.is_ascii() || c.is_ascii_digit());
                State::from_word(word)
                    .unwrap_or_else(|| panic!("unknown state {cell:?} in row |{line}"))
            })
            .collect();
        rows.push((cells[0].to_owned(), states));
    }
    rows
}

#[test]
fn the_document_states_what_the_test_checks() {
    let document = document_rows();
    let expected: Vec<(String, Vec<State>)> = ROWS
        .iter()
        .map(|row| {
            (
                row.construct.to_owned(),
                row.cells.iter().map(|cell| cell.state).collect(),
            )
        })
        .collect();
    let mut seen = std::collections::HashSet::new();
    for (construct, _) in &document {
        assert!(
            seen.insert(construct),
            "docs/fidelity.md has two rows {construct:?}"
        );
    }
    let mut names = std::collections::HashSet::new();
    for row in ROWS {
        assert!(
            names.insert(row.construct),
            "ROWS has two rows {:?}",
            row.construct
        );
    }
    let document_names: Vec<_> = document.iter().map(|(name, _)| name.as_str()).collect();
    let expected_names: Vec<_> = expected.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        document_names, expected_names,
        "docs/fidelity.md and ROWS list different rows or orders"
    );
    for ((construct, written), (_, states)) in document.iter().zip(&expected) {
        assert_eq!(written, states, "docs/fidelity.md row {construct:?}");
    }
}

/// Note 1: the host dialects keep what pure OMML drops.
#[test]
fn host_omml_dialects_keep_run_properties() {
    use mathema::{OmmlOptions, OmmlRunProperties};
    for host in [
        OmmlRunProperties::WordprocessingMl,
        OmmlRunProperties::DrawingMl,
    ] {
        let options = OmmlOptions::default().with_run_properties(host);
        for source in [
            Source::Latex(r"\color{red}{x}"),
            Source::Latex(r"\text{\textbf{bold}}"),
            Source::Mathml(r#"<math><mstyle mathsize="13pt"><mi>x</mi></mstyle></math>"#),
        ] {
            let (_, diagnostics) = parse(source).to_omml_with_options(&options).unwrap();
            assert!(
                diagnostics.is_empty(),
                "{host:?} {source:?}: {diagnostics:?}"
            );
        }
    }
}

/// Note 2: MTEF 3 drops more than MTEF 5.
#[test]
fn mtef3_drops_colours_boxes_strikes_and_empty_limits() {
    use mathema::{MtefVersion, MtefWriteOptions};
    let options = MtefWriteOptions::new(MtefVersion::V3);
    for (input, message) in [
        (r"\color{red}{x}", "MTEF 3 has no colours"),
        (r"\boxed{x}", "MTEF 3 has no box template"),
        (
            r"\cancel{xy}",
            "MTEF 3 can strike out only a single character",
        ),
        (r"\sum_{}x", "MTEF does not keep empty limits"),
    ] {
        let (_, diagnostics) = parse(Source::Latex(input))
            .to_mtef_bytes_with_diagnostics(&options)
            .unwrap();
        assert!(
            diagnostics.iter().any(|d| d.message.contains(message)),
            "{input}: {diagnostics:?}"
        );
    }
}

/// Note 3: the pdfLaTeX profile cannot write alpha.
#[test]
fn pdflatex_profile_reports_alpha() {
    let config = Config::default().with_latex_profile(mathema::LatexProfile::PdfLaTeX);
    for (input, message) in [
        (
            r"\textcolor{#ff000080}{x}",
            "cannot represent partial alpha",
        ),
        (r"\textcolor{#ff000000}{x}", "cannot represent zero alpha"),
    ] {
        let (_, diagnostics) = mathema::convert_with_config_and_diagnostics(
            input,
            mathema::Format::LaTeX,
            mathema::Format::LaTeX,
            &config,
        )
        .unwrap();
        assert!(
            diagnostics.iter().any(|d| d.message.contains(message)),
            "{input}: {diagnostics:?}"
        );
    }
}

/// Note 7: Lenient MTEF output replaces what Strict rejects.
#[test]
fn lenient_mtef_replaces_characters_outside_the_bmp() {
    let config = Config::default().with_strictness(mathema::Strictness::Lenient);
    let result = from_latex_with("😀", &config).unwrap();
    let (_, diagnostics) = result.to_mtef_with_diagnostics().unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message.contains("U+FFFD was written instead")),
        "{diagnostics:?}"
    );
}

/// A writer diagnostic that only notes metadata is `Info`; the matrix's
/// lossy cells are reported at the severity their writer chose.
#[test]
fn ignored_intent_is_reported_as_information() {
    let result = parse(Source::LatexIntent(r"\operatorname{foo} x"));
    let (_, diagnostics) = result
        .to_mathml_with_options_and_diagnostics(&MathmlOptions::standard())
        .unwrap();
    assert!(diagnostics.iter().any(|d| {
        d.kind == DiagnosticKind::Info && d.message.contains("function_intent was ignored")
    }));
}
