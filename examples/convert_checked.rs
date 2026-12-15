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

use mathema::{DiagnosticCode, DiagnosticKind, DiagnosticRecord, Format, MathmlOptions};

/// The policy of this example: accept reader notes and informational writer
/// notes, reject a writer warning (something visible was approximated or
/// dropped) and any undefined command.
fn acceptable(record: &DiagnosticRecord) -> bool {
    match record.code {
        DiagnosticCode::UndefinedCommand => false,
        DiagnosticCode::TargetLoss => record.kind != DiagnosticKind::Warning,
        _ => true,
    }
}

fn report(target: &str, records: &[DiagnosticRecord]) -> bool {
    for record in records {
        println!(
            "  {target}: {} {} {:?}: {}",
            record.phase.as_str(),
            record.code.as_str(),
            record.kind,
            record.message
        );
    }
    records.iter().all(acceptable)
}

fn main() -> Result<(), mathema::Error> {
    let mut inputs: Vec<String> = std::env::args().skip(1).collect();
    if inputs.is_empty() {
        inputs = [r"\frac{a}{b}", r"\colorbox{yellow}{x}", r"\foo{x}"]
            .map(String::from)
            .to_vec();
    }
    for input in &inputs {
        println!("{input}");
        // Parse once, then write each destination with its diagnostics.
        let parsed = mathema::from_latex(input)?;
        for target in [
            Format::MathML,
            Format::Omml,
            Format::Mtef,
            Format::UnicodeMath,
        ] {
            let records = parsed.diagnostics_for(target)?;
            let verdict = if report(target.as_str(), &records) {
                "accepted"
            } else {
                "rejected"
            };
            println!("  {}: {verdict}", target.as_str());
        }
        // Schema-oriented MathML 3 for strict consumers: the Standard profile.
        let (_mathml, diagnostics) =
            parsed.to_mathml_with_options_and_diagnostics(&MathmlOptions::standard())?;
        for diagnostic in diagnostics {
            println!(
                "  mathml standard: write {:?}: {}",
                diagnostic.kind, diagnostic.message
            );
        }
    }
    Ok(())
}
