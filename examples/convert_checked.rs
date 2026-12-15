//! A production-style conversion that treats diagnostics as part of the result.
//!
//! A successful conversion is not necessarily lossless: the destination may
//! approximate or drop what it cannot express (see docs/fidelity.md). This
//! example converts each argument (or a few samples) from LaTeX to every text
//! format, prints every diagnostic with its stable code, and rejects a
//! conversion whose writer reported a visible loss.
//!
//! ```sh
//! cargo run --example convert_checked -- '\colorbox{yellow}{x}' '\frac{a}{b}'
//! ```

use mathema::{ConvertResult, Diagnostic, DiagnosticCode, DiagnosticKind, MathmlOptions};

/// The policy of this example: accept reader notes and informational writer
/// notes, reject a writer warning (something visible was approximated or
/// dropped) and any undefined command.
///
/// Some real losses are reported at `Info` level, such as a font size the
/// destination cannot write, and the private metadata the standard MathML
/// profile removes. A caller that needs every construct
/// preserved rejects writer notes of either kind.
fn reader_acceptable(parsed: &ConvertResult) -> bool {
    parsed
        .diagnostic_records()
        .iter()
        .all(|record| record.code != DiagnosticCode::UndefinedCommand)
}

fn writer_acceptable(diagnostics: &[Diagnostic]) -> bool {
    diagnostics
        .iter()
        .all(|diagnostic| diagnostic.kind != DiagnosticKind::Warning)
}

type Writer = fn(&ConvertResult) -> mathema::Result<(String, Vec<Diagnostic>)>;

fn main() -> Result<(), mathema::Error> {
    let mut inputs: Vec<String> = std::env::args().skip(1).collect();
    if inputs.is_empty() {
        inputs = [r"\frac{a}{b}", r"\colorbox{yellow}{x}", r"\foo{x}"]
            .map(String::from)
            .to_vec();
    }
    let targets: [(&str, Writer); 5] = [
        ("mathml", ConvertResult::to_mathml_with_diagnostics),
        // Schema-oriented MathML 3 for strict consumers.
        ("mathml standard", |parsed| {
            parsed.to_mathml_with_options_and_diagnostics(&MathmlOptions::standard())
        }),
        ("omml", ConvertResult::to_omml_with_diagnostics),
        ("mtef", ConvertResult::to_mtef_with_diagnostics),
        (
            "unicodemath",
            ConvertResult::to_unicode_math_with_diagnostics,
        ),
    ];
    for input in &inputs {
        println!("{input}");
        // Parse once. The reader's records apply to every destination.
        let parsed = mathema::from_latex(input)?;
        for record in parsed.diagnostic_records() {
            println!(
                "  read {} {:?}: {}",
                record.code.as_str(),
                record.kind,
                record.message
            );
        }
        let read_ok = reader_acceptable(&parsed);
        // One conversion gives the output and its writer diagnostics.
        for (target, write) in targets {
            let (output, diagnostics) = write(&parsed)?;
            for diagnostic in &diagnostics {
                println!(
                    "  {target}: write target_loss {:?}: {}",
                    diagnostic.kind, diagnostic.message
                );
            }
            if read_ok && writer_acceptable(&diagnostics) {
                println!("  {target}: accepted ({} bytes)", output.len());
            } else {
                println!("  {target}: rejected");
            }
        }
    }
    Ok(())
}
