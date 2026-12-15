//! Checks the construct × destination loss matrix in `docs/fidelity.md`.
//!
//! Every row of the document's table is listed here with one representative
//! input. The test reads the table, requires it to state exactly what
//! [`ROWS`] states, and converts each input to every destination to check
//! that state: a kept cell has no writer diagnostic, an approximated or
//! dropped cell has the diagnostic quoted here, a rejected cell fails, and a
//! silent cell has no diagnostic at all. A writer change that adds, removes
//! or rewords a loss therefore fails here until the document is updated.

use mathema::writer::mathml::MathmlOptions;
use mathema::{
    Config, ConvertResult, DiagnosticCode, DiagnosticKind, DiagnosticPhase, from_latex_with,
    from_mathml_with, from_mtef_bytes_with,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Written as read, with no writer diagnostic.
    Kept,
    /// Written differently, with a diagnostic.
    Approx,
    /// Left out, with a diagnostic.
    Dropped,
    /// The conversion fails.
    Rejected,
    /// Lost by the reader, before any writer, with a reader diagnostic.
    Read,
    /// Lost or changed with no diagnostic.
    Silent,
    /// The construct does not apply to this destination.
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

/// Where the diagnostic of a lossy cell comes from.
#[derive(Clone, Copy, Debug)]
enum Evidence {
    /// A writer diagnostic whose message contains the text.
    Write(&'static str),
    /// A reader record with this code whose message contains the text.
    Read(DiagnosticCode, &'static str),
    /// An error whose message contains the text.
    Error(&'static str),
    /// Nothing to check.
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

const fn dropped(message: &'static str) -> Cell {
    Cell {
        state: State::Dropped,
        evidence: Evidence::Write(message),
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

#[rustfmt::skip]
const ROWS: &[Row] = &[
    // ── Colour ──
    Row { construct: "Text colour", source: Source::Latex(r"\color{red}{x}"),
        cells: [K, K, K, dropped("run color needs host run properties"), K, K] },
    Row { construct: "Colour with partial alpha", source: Source::Latex(r"\textcolor{#ff000080}{x}"),
        cells: [K, K, approx("cannot represent partial alpha"), approx("does not preserve alpha"),
            approx("cannot represent color alpha"), K] },
    Row { construct: "Unrecognized colour value", source: Source::Latex(r"\color{not a color}x"),
        cells: [K, dropped("unsupported mathcolor"), dropped("unsupported mathcolor"),
            dropped("could not resolve the color value"), dropped("colour value could not be resolved"),
            dropped("the color not a color was dropped")] },
    Row { construct: "Box background and border colour", source: Source::Latex(r"\colorbox{yellow}{x}"),
        cells: [K, K, K, dropped("boxes have no background or border color"),
            dropped("cannot represent box colours"), dropped("drops background/border color")] },
    // ── Fonts and variants ──
    Row { construct: "Math alphabets", source: Source::Latex(r"\mathfrak{A}+\mathbb{R}+\mathcal{C}+\mathsf{x}"),
        cells: [K, K, K, K, approx("no equivalent of this math alphabet"), K] },
    Row { construct: "Upright identifier", source: Source::Latex(r"\mathrm{d}x"),
        cells: [K, K, K, K, K, approx("cannot represent an upright math alphabet")] },
    Row { construct: "Bold or italic text", source: Source::Latex(r"\text{\textbf{bold}}"),
        cells: [K, K, K, dropped("bold or italic normal text needs host run properties"), K,
            dropped("has no bold (\\textbf) text")] },
    Row { construct: "Monospace text", source: Source::Latex(r"\texttt{code}"),
        cells: [K, K, K, approx("cannot carry the Monospace math style"),
            approx("text has no font family"), dropped("has no monospace (\\texttt) text")] },
    Row { construct: "LaTeX size switch", source: Source::Latex(r"{\large x}"),
        cells: [K, K, K, dropped("does not preserve math style or size switches"),
            dropped("size switches are not written"), dropped("has no font sizes")] },
    Row { construct: "Absolute font size", source: Source::Mathml(r#"<math><mstyle mathsize="13pt"><mi>x</mi></mstyle></math>"#),
        cells: [dropped("font sizes were dropped"), K, K, dropped("font sizes need host run properties"),
            K, dropped("has no font sizes")] },
    // ── Math style ──
    Row { construct: "Math style switch", source: Source::Latex(r"\displaystyle\frac12"),
        cells: [K, K, K, dropped("does not preserve math style or size switches"),
            approx("their math style was applied to following content"), dropped("has no math style switch")] },
    Row { construct: "Style choice", source: Source::Latex(r"\mathchoice{a}{b}{c}{d}"),
        cells: [K, approx("keeps only the applicable branch"), approx("keeps only the applicable branch"),
            approx("keeps only the applicable style branch"), approx("cannot represent a style choice"),
            approx("keeps only the branch of \\mathchoice")] },
    // ── Environments ──
    Row { construct: "Array rules", source: Source::Latex(r"\begin{array}{cc}a&b\\\hline c&d\end{array}"),
        cells: [K, K, K, dropped("does not preserve array row stretch or rules"), K, dropped("omits table rules")] },
    Row { construct: "Mixed column alignment", source: Source::Latex(r"\begin{aligned}a&=b\\c&=d\end{aligned}"),
        cells: [K, K, K, approx("does not preserve math style or size switches"),
            approx("uses the first column's alignment"), approx("centers table columns")] },
    Row { construct: "Script-style cells", source: Source::Latex(r"\begin{smallmatrix}a&b\\c&d\end{smallmatrix}"),
        cells: [K, K, K, dropped("does not preserve math style or size switches"),
            approx("their math style was applied to following content"), dropped("has no style for the cells")] },
    Row { construct: "Line break", source: Source::Latex(r"a\\b"),
        cells: [K, K, K, dropped("does not preserve line breaks"), dropped("line break inside a line"),
            dropped("has no line break outside an equation array")] },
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
    Row { construct: "Movable integral limits", source: Source::Mathml(r#"<math><munderover><mo movablelimits="true">∫</mo><mi>a</mi><mi>b</mi></munderover></math>"#),
        cells: [K, K, K, approx("n-ary limits do not move with the style"),
            approx("n-ary limits do not move with the style"), K] },
    Row { construct: "Empty limit", source: Source::Latex(r"\sum_{}x"),
        cells: [K, K, K, K, K, K] },
    Row { construct: "Empty script beside an operator", source: Source::Latex(r"\max\nolimits_{}x"),
        cells: [K, K, K, K, dropped("does not keep empty scripts"), K] },
    // ── Accents ──
    Row { construct: "Accents", source: Source::Latex(r"\hat{x}+\vec{v}+\bar{y}+\dot{z}"),
        cells: [K, K, K, K, K, K] },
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
        cells: [K, K, K, dropped("does not preserve the \\scalebox factor"),
            dropped("cannot represent scaling"), K] },
    Row { construct: "Middle delimiter", source: Source::Latex(r"\left(x\middle/y\right)"),
        cells: [K, K, K, K, approx("middle delimiter outside a Dirac bracket"), K] },
    // ── Spacing and boxes ──
    Row { construct: "Positive space", source: Source::Latex(r"a\,b\;c\quad d\hspace{3em}e"),
        cells: [K, K, K, K, K, K] },
    Row { construct: "Negative space", source: Source::Latex(r"a\!b"),
        cells: [K, K, K, dropped("cannot represent negative space"), dropped("has no negative space"),
            approx("bounded approximation")] },
    Row { construct: "Atom spacing class", source: Source::Latex(r"a\mathrel{x}b"),
        cells: [K, dropped("does not preserve the math atom spacing class"),
            dropped("does not preserve the math atom spacing class"),
            dropped("does not preserve the math atom spacing class"),
            dropped("does not keep math atom classes"),
            dropped("does not preserve the math atom spacing class")] },
    Row { construct: "Raised box", source: Source::Latex(r"\raisebox{1em}{x}"),
        cells: [K, dropped("does not preserve the \\raisebox shift"), dropped("does not preserve the \\raisebox shift"),
            dropped("does not preserve the \\raisebox shift"), dropped("cannot represent a raised or lowered box"),
            dropped("does not preserve the \\raisebox shift")] },
    Row { construct: "Phantom", source: Source::Latex(r"\phantom{x}y"),
        cells: [K, K, K, K, dropped("cannot represent a phantom"), K] },
    Row { construct: "Rule", source: Source::Latex(r"\rule{1em}{1pt}"),
        cells: [K, K, K, approx("written as a space"), dropped("cannot represent a rule"),
            dropped("cannot represent a rule")] },
    Row { construct: "Horizontal strike", source: Source::Latex(r"\sout{x}"),
        cells: [approx("a horizontal strike has no cancel-package command"), K, K, K, K, K] },
    Row { construct: "Frame and diagonal strike", source: Source::Latex(r"\boxed{x}+\cancel{y}"),
        cells: [K, K, K, K, K, approx("its frame and padding are the reader's")] },
    // ── Operator names and undefined commands ──
    Row { construct: "Operator name", source: Source::Latex(r"\operatorname{foo} x"),
        cells: [K, K, K, K, K, approx("no spelling of the operator name")] },
    Row { construct: "Undefined command", source: Source::Latex(r"\foo{x}"),
        cells: [approx_read(UNDEFINED, "undefined control sequence \\foo"),
            approx_read(UNDEFINED, "undefined control sequence \\foo"),
            approx_read(UNDEFINED, "undefined control sequence \\foo"),
            approx_read(UNDEFINED, "undefined control sequence \\foo"),
            approx("an undefined LaTeX command was written as plain text"),
            approx("loses its command identity")] },
    // ── Intent ──
    Row { construct: "Function intent", source: Source::LatexIntent(r"\operatorname{foo} x"),
        cells: [NA, K, dropped("Config::function_intent was ignored"), NA, NA, NA] },
    Row { construct: "MathML intent on input", source: Source::Mathml(r#"<math><mi intent="velocity">v</mi></math>"#),
        cells: all(SILENT) },
    Row { construct: "MathML round-trip metadata", source: Source::Latex(r"\begin{matrix}a&b\end{matrix}"),
        cells: [NA, K, dropped("removed 1 private round-trip attribute"), NA, NA, NA] },
    // ── Characters ──
    Row { construct: "Characters outside the BMP", source: Source::Latex(r"\Bbbk+😀"),
        cells: [K, K, K, K, rejected("cannot be written in MTEF, whose character values have 16 bits"), K] },
    // ── MathType ──
    Row { construct: "MathType nudge", source: Source::Mtef(NUDGED_MTEF),
        cells: all(read(INTERPRETATION, "MTEF positional nudge metadata was dropped")) },
    // ── Content MathML and other reader-side losses ──
    Row { construct: "Content MathML", source: Source::Mathml(r"<math><apply><plus/><ci>a</ci><cn>2</cn></apply></math>"),
        cells: all(SILENT) },
    Row { construct: "Content MathML symbol", source: Source::Mathml(r#"<math><csymbol cd="foo">f</csymbol></math>"#),
        cells: all(read(INTERPRETATION, "<csymbol> operator identity was lowered")) },
    Row { construct: "MathML annotation", source: Source::Mathml(r#"<math><semantics><mi>x</mi><annotation encoding="application/x-tex">x</annotation></semantics></math>"#),
        cells: all(read(INTERPRETATION, "annotation was dropped")) },
    Row { construct: "MathML action", source: Source::Mathml(r#"<math><maction actiontype="toggle"><mi>x</mi><mi>y</mi></maction></math>"#),
        cells: all(read(INTERPRETATION, "maction alternate content and interactivity were dropped")) },
    Row { construct: "Hyperlink", source: Source::Latex(r"\href{https://example.com}{x}"),
        cells: all(read(INTERPRETATION, "\\href target URL was dropped")) },
];

fn parse(source: Source) -> ConvertResult {
    let config = Config::default();
    match source {
        Source::Latex(input) => from_latex_with(input, &config),
        Source::LatexIntent(input) => from_latex_with(input, &config.with_function_intent(true)),
        Source::Mathml(input) => from_mathml_with(input, &config),
        Source::Mtef(bytes) => from_mtef_bytes_with(bytes, &config),
    }
    .unwrap_or_else(|error| panic!("{source:?} does not read: {error}"))
}

struct Record {
    phase: DiagnosticPhase,
    kind: DiagnosticKind,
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
            kind: record.kind,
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
        kind: diagnostic.kind,
        code: DiagnosticCode::TargetLoss,
        message: diagnostic.message,
    }));
    Ok((output, records))
}

/// Whether a writer diagnostic says something was lost. The standard
/// profile's note that it removed private metadata is the profile working
/// as documented, and is checked by its own row.
fn reports_loss(record: &Record, column: usize) -> bool {
    record.phase == DiagnosticPhase::Write
        && !(column == 2 && record.message.contains("private round-trip attribute"))
}

fn check(row: &Row, column: usize, cell: Cell, result: &ConvertResult) {
    let at = format!("{} → {}", row.construct, COLUMNS[column]);
    let converted = convert(result, column);
    if cell.state == State::Rejected {
        let Evidence::Error(message) = cell.evidence else {
            unreachable!()
        };
        match converted {
            Err(error) => assert!(error.contains(message), "{at}: {error}"),
            Ok(_) => panic!("{at}: converted, but the matrix says rejected"),
        }
        return;
    }
    let (output, records) = converted.unwrap_or_else(|error| panic!("{at}: {error}"));
    let messages: Vec<_> = records
        .iter()
        .map(|record| format!("{:?} {:?}: {}", record.phase, record.kind, record.message))
        .collect();
    match cell.state {
        State::NotApplicable => {},
        State::Kept => assert!(
            !records.iter().any(|record| reports_loss(record, column)),
            "{at}: the matrix says kept, but {messages:#?}"
        ),
        State::Silent => assert!(
            records.is_empty(),
            "{at}: the matrix says silent, but {messages:#?}"
        ),
        State::Approx | State::Dropped | State::Read => match cell.evidence {
            Evidence::Write(message) => assert!(
                records
                    .iter()
                    .any(|record| record.phase == DiagnosticPhase::Write
                        && record.message.contains(message)),
                "{at}: no writer diagnostic contains {message:?}: {messages:#?}"
            ),
            Evidence::Read(code, message) => {
                assert!(
                    records
                        .iter()
                        .any(|record| record.phase == DiagnosticPhase::Read
                            && record.code == code
                            && record.message.contains(message)),
                    "{at}: no {code:?} reader record contains {message:?}: {messages:#?}"
                );
                if cell.state == State::Read {
                    // Lost before writing: no writer can report it again.
                    assert!(
                        !records.iter().any(|record| reports_loss(record, column)),
                        "{at}: {messages:#?}"
                    );
                }
            },
            Evidence::Error(_) | Evidence::None => unreachable!("{at}"),
        },
        State::Rejected => unreachable!(),
    }
    let _ = output;
}

#[test]
fn every_cell_of_the_matrix_holds() {
    for row in ROWS {
        let result = parse(row.source);
        for (column, &cell) in row.cells.iter().enumerate() {
            check(row, column, cell, &result);
        }
    }
}

#[test]
fn function_intent_is_written_only_by_the_round_trip_profile() {
    let result = parse(Source::LatexIntent(r"\operatorname{foo} x"));
    let (round_trip, _) = convert(&result, 1).unwrap();
    assert!(round_trip.contains("intent="), "{round_trip}");
    let (standard, _) = convert(&result, 2).unwrap();
    assert!(!standard.contains("intent="), "{standard}");
}

#[test]
fn silent_rows_change_the_output() {
    // MathML `intent` other than the writer's own application is not read.
    let result = parse(Source::Mathml(
        r#"<math><mi intent="velocity">v</mi></math>"#,
    ));
    let (mathml, _) = convert(&result, 1).unwrap();
    assert!(!mathml.contains("intent"), "{mathml}");
    // Content MathML is lowered to Presentation and never written back.
    let result = parse(Source::Mathml(
        r"<math><apply><plus/><ci>a</ci><cn>2</cn></apply></math>",
    ));
    let (mathml, _) = convert(&result, 1).unwrap();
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
    for (row, (construct, states)) in expected.iter().enumerate() {
        let found = document.iter().find(|(name, _)| name == construct);
        let Some((_, written)) = found else {
            panic!("docs/fidelity.md has no row {construct:?} (row {row} here)");
        };
        assert_eq!(written, states, "docs/fidelity.md row {construct:?}");
    }
    for (construct, _) in &document {
        assert!(
            expected.iter().any(|(name, _)| name == construct),
            "docs/fidelity.md row {construct:?} is not checked by tests/fidelity_matrix.rs"
        );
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
