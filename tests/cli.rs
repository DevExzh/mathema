#![cfg(feature = "cli")]

use assert_cmd::Command;
use predicates::prelude::*;

fn mathema() -> Command {
    Command::cargo_bin("mathema").unwrap()
}

#[test]
fn convert_inline_latex_to_mathml() {
    mathema()
        .args(["convert", "--from", "latex", "--to", "mathml", "x^2"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<math"));
}

#[test]
fn convert_mathml_standard_profile_removes_private_attributes() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "mathml",
            "--mathml-profile",
            "standard",
            r"\color{red}{x}",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("<math"))
        .stdout(predicate::str::contains("data-").not());
}

#[test]
fn convert_mathml_round_trip_profile_matches_default_output() {
    let default_output = mathema()
        .args(["convert", "--from", "latex", "--to", "mathml", "x^2"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let explicit_output = mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "mathml",
            "--mathml-profile",
            "round-trip",
            "x^2",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(default_output, explicit_output);
}

#[test]
fn mathml_profile_rejects_an_incompatible_target() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "latex",
            "--mathml-profile",
            "standard",
            "x",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("requires --to mathml"));
}

#[test]
fn mathml_standard_profile_applies_to_batch_files() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out");
    let first = dir.path().join("first.tex");
    let second = dir.path().join("second.tex");
    std::fs::write(&first, "x^2").unwrap();
    std::fs::write(&second, "\\frac{1}{2}").unwrap();
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "mathml",
            "--mathml-profile",
            "standard",
            "--output",
            output.to_str().unwrap(),
            first.to_str().unwrap(),
            second.to_str().unwrap(),
        ])
        .assert()
        .success();
    for name in ["first.mml", "second.mml"] {
        let text = std::fs::read_to_string(output.join(name)).unwrap();
        assert!(!text.contains("data-"), "{name}: {text}");
    }
}

#[test]
fn radix_stays_on_the_whole_hexadecimal_number_through_cli_latex() {
    let source = r#"<math><cn type="integer" base="16">FF</cn></math>"#;
    let latex = mathema()
        .args(["convert", "-f", "mathml", "-t", "latex", source])
        .assert()
        .success();
    let mathml = mathema()
        .args(["convert", "-f", "latex", "-t", "mathml"])
        .write_stdin(latex.get_output().stdout.clone())
        .assert()
        .success();
    let output = std::str::from_utf8(&mathml.get_output().stdout).unwrap();
    let document = roxmltree::Document::parse(output).unwrap();
    let subscript = document.root_element().first_element_child().unwrap();
    assert_eq!(subscript.tag_name().name(), "msub", "{output}");
    assert!(subscript.next_sibling_element().is_none(), "{output}");
    let fields: Vec<String> = subscript
        .children()
        .filter(|n| n.is_element())
        .map(|n| {
            n.descendants()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect()
        })
        .collect();
    assert_eq!(fields, ["FF", "16"]);
}

#[test]
fn convert_stdin_latex_to_mathml() {
    mathema()
        .args(["convert", "--from", "latex", "--to", "mathml"])
        .write_stdin("x^2")
        .assert()
        .success()
        .stdout(predicate::str::contains("<math"));
}

#[test]
fn dash_is_stdout_for_output_and_stdin_for_input() {
    let dir = tempfile::tempdir().unwrap();
    let expected = mathema()
        .args(["convert", "--from", "latex", "--to", "mathml", "x^2"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-f", "latex", "-t", "mathml", "-o", "-", "x^2"])
        .assert()
        .success()
        .stdout(expected.clone());
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-f", "latex", "-t", "mathml", "-o", "-", "-"])
        .write_stdin("x^2")
        .assert()
        .success()
        .stdout(expected);
    // `--inline` keeps `-` as an expression.
    mathema()
        .args(["convert", "-f", "latex", "-t", "mathml", "--inline", "-"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<mo>−</mo>"));
    assert!(!dir.path().join("-").exists(), "-o - wrote a file named -");
}

#[cfg(feature = "render")]
#[test]
fn render_dash_output_is_stdout() {
    let dir = tempfile::tempdir().unwrap();
    mathema()
        .current_dir(dir.path())
        .args(["render", "-f", "latex", "-o", "-", "-"])
        .write_stdin("x^2")
        .assert()
        .success()
        .stdout(predicate::str::starts_with("<svg"));
    assert!(!dir.path().join("-").exists(), "-o - wrote a file named -");
}

#[test]
fn dash_is_refused_for_a_batch() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.tex", "b.tex"] {
        std::fs::write(dir.path().join(name), "x").unwrap();
    }
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-f", "latex", "-t", "mathml", "-o", "-"])
        .args(["a.tex", "b.tex"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("single input"));
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-f", "latex", "-t", "mathml", "a.tex", "-"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("cannot be combined"));
    assert!(!dir.path().join("-").exists());
    assert!(!dir.path().join("a.mml").exists());
}

#[test]
fn convert_stdin_latex_preserves_control_space() {
    mathema()
        .args(["convert", "--from", "latex", "--to", "latex"])
        .write_stdin("x\\ ")
        .assert()
        .success()
        .stdout(predicate::str::contains("x\\ "));
}

#[test]
fn convert_reports_warnings_by_default_on_stderr() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "unicodemath",
            r"\colorbox{red}{$x$}",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("x"))
        .stdout(predicate::str::contains("warning").not())
        .stderr(predicate::str::contains("warning"))
        .stderr(predicate::str::contains("color"));
}

#[test]
fn convert_reports_unicode_math_style_losses_on_stderr() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "unicodemath",
            r"\cfrac{1}{2}",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("1/2"))
        .stderr(predicate::str::contains(r"\cfrac"));
}

#[test]
fn convert_diagnostics_stay_on_stderr() {
    mathema()
        .args([
            "convert",
            "--diagnostics",
            "--from",
            "latex",
            "--to",
            "unicodemath",
            r"\colorbox{red}{$x$}",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("x"))
        .stdout(predicate::str::contains("warning").not())
        .stderr(predicate::str::contains("warning"))
        .stderr(predicate::str::contains("color"));
}

#[test]
fn convert_batch_latex_preserves_control_space() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out");
    let first = dir.path().join("first.tex");
    let second = dir.path().join("second.tex");
    std::fs::write(&first, "x\\ ").unwrap();
    std::fs::write(&second, "y\\ ").unwrap();

    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "latex",
            "--output",
            output.to_str().unwrap(),
            first.to_str().unwrap(),
            second.to_str().unwrap(),
        ])
        .assert()
        .success();

    assert_eq!(
        std::fs::read_to_string(output.join("first.tex")).unwrap(),
        "x\\ "
    );
    assert_eq!(
        std::fs::read_to_string(output.join("second.tex")).unwrap(),
        "y\\ "
    );
}

#[test]
fn convert_missing_to_flag() {
    mathema()
        .args(["convert", "--from", "latex", "x^2"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--to"));
}

#[test]
fn validate_valid_latex() {
    mathema()
        .args(["validate", "--from", "latex", "x^2"])
        .assert()
        .success()
        .stdout(predicate::str::contains("valid"));
}

#[test]
fn validate_stdin_latex_preserves_control_space() {
    mathema()
        .args(["validate", "--from", "latex"])
        .write_stdin("x\\ ")
        .assert()
        .success()
        .stdout(predicate::str::contains("valid"));
}

#[test]
fn validate_lenient_reports_diagnostics_on_stderr() {
    mathema()
        .args([
            "validate",
            "--lenient",
            "--diagnostics",
            "--from",
            "latex",
            r"\unknowncommand{x}",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("valid"))
        .stderr(predicate::str::contains("undefined"));
}

#[test]
fn validate_reports_reader_diagnostics_without_same_format_writer_losses() {
    mathema()
        .args([
            "validate",
            "--diagnostics",
            "--from",
            "unicodemath",
            "■(a&b@c&d)",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("valid"))
        .stderr(predicate::str::contains("centers table columns").not());
}

#[test]
fn validate_batch_latex_preserves_control_space() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.tex");
    let second = dir.path().join("second.tex");
    std::fs::write(&first, "x\\ ").unwrap();
    std::fs::write(&second, "y\\ ").unwrap();

    mathema()
        .args([
            "validate",
            "--from",
            "latex",
            first.to_str().unwrap(),
            second.to_str().unwrap(),
        ])
        .assert()
        .success();
}

#[test]
fn validate_invalid_mathml() {
    mathema()
        .args(["validate", "--from", "mathml", "not xml <<<"])
        .assert()
        .failure();
}

#[test]
fn validate_auto_detect() {
    mathema()
        .args(["validate", "\\frac{1}{2}"])
        .assert()
        .success();
}

#[test]
fn binary_mtef_rejects_inline_input() {
    mathema()
        .args([
            "convert",
            "--from",
            "mtef",
            "--mtef-binary",
            "--to",
            "latex",
            "0011aabb",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("file path or stdin"));
}

#[test]
fn text_file_input_is_bounded_before_parsing() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("large.tex");
    std::fs::write(&input, vec![b'x'; 4 * 1024 * 1024 + 1]).unwrap();

    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "mathml",
            input.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "input size 4194305 bytes exceeds configured limit of 4194304 bytes",
        ));
}

#[test]
fn binary_file_input_is_bounded_before_decoding() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("large.mtef");
    std::fs::write(&input, vec![0xff; 4 * 1024 * 1024 + 1]).unwrap();

    mathema()
        .args([
            "convert",
            "--mtef-binary",
            "--to",
            "latex",
            input.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "input size 4194305 bytes exceeds configured limit of 4194304 bytes",
        ));
}

#[test]
fn binary_stdin_is_bounded_before_decoding() {
    mathema()
        .args(["convert", "--mtef-binary", "--to", "latex"])
        .write_stdin(vec![0xff; 4 * 1024 * 1024 + 1])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "input size 4194305 bytes exceeds configured limit of 4194304 bytes",
        ));
}

#[test]
fn omml_dialect_pure_reports_host_color_loss() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "omml",
            "--omml-dialect",
            "pure",
            r"\color{red}{x}",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("<m:oMath"))
        .stdout(predicate::str::contains("<w:color").not())
        .stderr(predicate::str::contains("run color"));
}

#[test]
fn omml_dialect_word_preserves_color() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "omml",
            "--omml-dialect",
            "word",
            r"\color{red}{x}",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(r#"<w:color w:val="FF0000"/>"#))
        .stderr(predicate::str::contains("warning").not());
}

#[test]
fn omml_dialect_drawing_preserves_color() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "omml",
            "--omml-dialect",
            "drawing",
            r"\color{red}{x}",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(r#"<a:srgbClr val="FF0000"/>"#))
        .stderr(predicate::str::contains("warning").not());
}

#[test]
fn omml_dialect_applies_to_batch_conversion() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.tex");
    let second = dir.path().join("second.tex");
    let output = dir.path().join("out");
    std::fs::write(&first, r"\color{red}{x}").unwrap();
    std::fs::write(&second, r"\color{blue}{y}").unwrap();

    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "omml",
            "--omml-dialect",
            "word",
            "--output",
            output.to_str().unwrap(),
            first.to_str().unwrap(),
            second.to_str().unwrap(),
        ])
        .assert()
        .success();
    assert!(
        std::fs::read_to_string(output.join("first.omml"))
            .unwrap()
            .contains("<w:color")
    );
    assert!(
        std::fs::read_to_string(output.join("second.omml"))
            .unwrap()
            .contains("<w:color")
    );
}

#[test]
fn omml_atom_boxes_choose_the_boxes_of_any_dialect() {
    for (arguments, boxed) in [
        (&[][..], true),
        (&["--omml-dialect", "word"], false),
        (&["--omml-atom-boxes", "omit"], false),
        (
            &["--omml-dialect", "word", "--omml-atom-boxes", "keep"],
            true,
        ),
    ] {
        let output = mathema()
            .args(["convert", "-f", "latex", "-t", "omml"])
            .args(arguments)
            .arg("a{+}b")
            .output()
            .unwrap();
        let omml = String::from_utf8(output.stdout).unwrap();
        assert_eq!(omml.contains("<m:box>"), boxed, "{arguments:?}: {omml}");
    }
    let wrong = mathema()
        .args([
            "convert",
            "-f",
            "latex",
            "-t",
            "mathml",
            "--omml-atom-boxes",
            "omit",
            "x",
        ])
        .output()
        .unwrap();
    assert!(!wrong.status.success());
}

#[test]
fn omml_dialect_rejects_non_omml_targets() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "mathml",
            "--omml-dialect",
            "word",
            "x",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("requires --to omml"));
}

#[cfg(feature = "render")]
#[test]
fn render_latex_to_svg() {
    mathema()
        .args(["render", "--from", "latex", "x^2"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with("<svg"));
}

#[cfg(feature = "render")]
#[test]
fn render_svg_backend_can_select_text_explicitly() {
    mathema()
        .args(["render", "--from", "latex", "--svg-mode", "text", "x^2"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<text"));
}

#[cfg(feature = "render")]
#[test]
fn convert_svg_uses_standalone_outlines_by_default() {
    mathema()
        .args(["convert", "--from", "latex", "--to", "svg", "x^2"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<path"))
        .stdout(predicate::str::contains("<use"));
}

#[cfg(feature = "render")]
#[test]
fn convert_svg_can_select_text_backend() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "svg",
            "--svg-mode",
            "text",
            "x^2",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("<text"));
}

#[cfg(feature = "render")]
#[test]
fn render_reports_recovery_on_stderr() {
    mathema()
        .args(["render", "--lenient", "-f", "latex", r"\frac{1"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with("<svg"))
        .stderr(predicate::str::contains("<inline>: warning:"));
}

#[cfg(feature = "render")]
#[test]
fn batch_render_names_the_file_that_needed_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("good.tex");
    let incomplete = dir.path().join("incomplete.tex");
    std::fs::write(&good, "x").unwrap();
    std::fs::write(&incomplete, r"\frac{1").unwrap();
    mathema()
        .args(["render", "--lenient"])
        .arg(&good)
        .arg(&incomplete)
        .assert()
        .success()
        .stderr(predicate::str::contains("incomplete.tex: warning:"))
        .stderr(predicate::str::contains("good.tex: warning:").not());
    assert!(incomplete.with_extension("svg").is_file());
}

#[cfg(feature = "render")]
#[test]
fn render_with_font_size() {
    mathema()
        .args(["render", "--from", "latex", "--font-size", "24", "x^2"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with("<svg"));
}

#[cfg(feature = "render")]
#[test]
fn render_stdin_latex_preserves_control_space() {
    mathema()
        .args(["render", "--from", "latex", "--format", "svg"])
        .write_stdin("x\\ ")
        .assert()
        .success()
        .stdout(predicate::str::starts_with("<svg"));
}

#[cfg(feature = "render")]
#[test]
fn render_batch_latex_preserves_control_space() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out");
    let first = dir.path().join("first.tex");
    let second = dir.path().join("second.tex");
    std::fs::write(&first, "x\\ ").unwrap();
    std::fs::write(&second, "y\\ ").unwrap();

    mathema()
        .args([
            "render",
            "--from",
            "latex",
            "--format",
            "svg",
            "--output",
            output.to_str().unwrap(),
            first.to_str().unwrap(),
            second.to_str().unwrap(),
        ])
        .assert()
        .success();

    assert!(
        std::fs::read_to_string(output.join("first.svg"))
            .unwrap()
            .starts_with("<svg")
    );
    assert!(
        std::fs::read_to_string(output.join("second.svg"))
            .unwrap()
            .starts_with("<svg")
    );
}

// --- Auto-detection tests ---

#[test]
fn convert_auto_detect_latex() {
    // No --from flag; content sniffing detects LaTeX
    mathema()
        .args(["convert", "--to", "mathml", "\\sqrt{2}"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<math"));
}

#[test]
fn convert_auto_detect_mathml() {
    mathema()
        .args(["convert", "--to", "latex", "<math><mi>x</mi></math>"])
        .assert()
        .success();
}

#[test]
fn convert_auto_detect_fails_ambiguous() {
    // Plain text "hello" can't be detected
    mathema()
        .args(["convert", "--to", "mathml", "hello"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("could not detect"));
}

// --- File I/O tests ---

#[test]
fn convert_file_input() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.tex");
    std::fs::write(&input, "x^2").unwrap();

    mathema()
        .args(["convert", "--to", "mathml", input.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("<math"));
}

#[test]
fn convert_file_output() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.mml");

    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "mathml",
            "--output",
            output.to_str().unwrap(),
            "x^2",
        ])
        .assert()
        .success();

    let content = std::fs::read_to_string(&output).unwrap();
    assert!(content.contains("<math"));
}

#[test]
fn convert_file_not_found() {
    // Single nonexistent path is treated as inline text (not a file);
    // without --from, auto-detection fails on a filesystem-looking string.
    mathema()
        .args(["convert", "--to", "mathml", "/nonexistent/path/file.tex"])
        .assert()
        .failure();
}

// --- Exit code tests ---

#[test]
fn exit_code_success() {
    mathema()
        .args(["convert", "--from", "latex", "--to", "mathml", "x"])
        .assert()
        .code(0);
}

#[test]
fn exit_code_data_error() {
    mathema()
        .args([
            "convert",
            "--from",
            "mathml",
            "--to",
            "latex",
            "not xml <<<",
        ])
        .assert()
        .code(65); // EX_DATAERR
}

// --- Help text tests ---

#[test]
fn help_flag() {
    mathema()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Convert math formulas"));
}

#[test]
fn convert_help() {
    mathema()
        .args(["convert", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--to"));
}

#[test]
fn validate_help() {
    mathema()
        .args(["validate", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--from"));
}

// --- Edge cases ---

#[test]
fn convert_empty_input() {
    mathema()
        .args(["convert", "--from", "latex", "--to", "mathml", ""])
        .assert()
        .success();
}

#[test]
fn no_subcommand_shows_help() {
    mathema()
        .assert()
        .failure()
        .stderr(predicate::str::contains("Usage"));
}

#[test]
fn convert_latex_profile_selects_pdf_latex_box_spelling() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "latex",
            "--latex-profile",
            "pdflatex",
            r"\colorbox{#f00}{x^2}",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(r"\colorbox[HTML]{ff0000}"))
        .stdout(predicate::str::contains(r"\ensuremath"));
}

#[test]
fn latex_output_profile_requires_a_latex_target() {
    mathema()
        .args([
            "convert",
            "-f",
            "latex",
            "-t",
            "mathml",
            "--latex-profile",
            "pdflatex",
            "x",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--to latex"));
}

#[test]
fn output_byte_flag_restricts_and_lifts_conversion() {
    mathema()
        .args([
            "convert",
            "-f",
            "latex",
            "-t",
            "mathml",
            "--max-output-bytes",
            "8",
            "x",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("output byte limit of 8"))
        .stderr(predicate::str::contains("--max-output-bytes"));
    mathema()
        .args([
            "convert",
            "-f",
            "latex",
            "-t",
            "mathml",
            "--max-output-bytes",
            "unlimited",
            "x",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("<mi>x</mi>"));
}

#[cfg(feature = "raster")]
#[test]
fn render_flags_limit_pixel_allocation_and_encoded_output() {
    for (flag, expected) in [
        ("--max-pixels", "pixel"),
        ("--max-output-bytes", "output byte limit"),
    ] {
        mathema()
            .args(["render", "-f", "latex", "--format", "png", flag, "1", "x"])
            .assert()
            .failure()
            .stderr(predicate::str::contains(expected))
            .stderr(predicate::str::contains(flag));
    }
    mathema()
        .args([
            "render",
            "-f",
            "latex",
            "--format",
            "png",
            "--max-pixels",
            "unlimited",
            "x",
        ])
        .assert()
        .success();
}

#[test]
fn batch_conversion_refuses_to_overwrite_its_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.tex");
    let b = dir.path().join("b.tex");
    std::fs::write(&a, "x^2").unwrap();
    std::fs::write(&b, "y").unwrap();
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-f", "latex", "-t", "latex", "a.tex", "b.tex"])
        .assert()
        .failure()
        .code(73)
        .stderr(predicate::str::contains("refusing to overwrite the input"))
        .stderr(predicate::str::contains("nothing was written"));
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "x^2");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "y");
}

#[test]
fn batch_conversion_refuses_an_output_that_is_another_input() {
    let dir = tempfile::tempdir().unwrap();
    let tex = dir.path().join("a.tex");
    let mml = dir.path().join("a.mml");
    let original = "<math><mi>y</mi></math>";
    std::fs::write(&tex, "x").unwrap();
    std::fs::write(&mml, original).unwrap();
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-t", "mathml", "a.tex", "a.mml"])
        .assert()
        .failure()
        .code(73)
        .stderr(predicate::str::contains("would overwrite the input"));
    assert_eq!(std::fs::read_to_string(&mml).unwrap(), original);
}

#[test]
fn batch_conversion_detects_stem_collisions_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    for sub in ["a", "b"] {
        std::fs::create_dir(dir.path().join(sub)).unwrap();
        std::fs::write(dir.path().join(sub).join("x.tex"), "x").unwrap();
    }
    let out = dir.path().join("out");
    // Relative paths keep the message short enough not to be wrapped.
    mathema()
        .current_dir(dir.path())
        .args([
            "convert", "-f", "latex", "-t", "mathml", "-o", "out", "a/x.tex", "b/x.tex",
        ])
        .assert()
        .failure()
        .code(73)
        .stderr(predicate::str::contains("would both be written to"));
    assert!(!out.exists(), "no output directory or file may be created");
}

#[test]
fn batch_conversion_detects_a_repeated_input() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.tex");
    std::fs::write(&a, "x").unwrap();
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-f", "latex", "-t", "mathml", "a.tex", "./a.tex"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("would both be written to"));
    assert!(!dir.path().join("a.mml").exists());
}

#[cfg(feature = "render")]
#[test]
fn batch_render_detects_stem_collisions_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    for sub in ["a", "b"] {
        std::fs::create_dir(dir.path().join(sub)).unwrap();
        std::fs::write(dir.path().join(sub).join("x.tex"), "x").unwrap();
    }
    let out = dir.path().join("out");
    mathema()
        .current_dir(dir.path())
        .args(["render", "-f", "latex", "-o", "out", "a/x.tex", "b/x.tex"])
        .assert()
        .failure()
        .code(73)
        .stderr(predicate::str::contains("would both be written to"));
    assert!(!out.exists());
}

#[test]
fn a_missing_file_is_not_converted_as_an_expression() {
    let dir = tempfile::tempdir().unwrap();
    mathema()
        .current_dir(dir.path())
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "mathml",
            "missing.tex",
        ])
        .assert()
        .failure()
        .code(66)
        .stderr(predicate::str::contains("no such file: missing.tex"))
        .stderr(predicate::str::contains("--inline"));
}

#[test]
fn inline_reads_a_path_like_argument_as_an_expression() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.tex"), "y").unwrap();
    mathema()
        .current_dir(dir.path())
        .args([
            "convert", "--inline", "--from", "latex", "--to", "mathml", "x.tex",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("<mi>x</mi>"))
        .stdout(predicate::str::contains("<mi>y</mi>").not());
    mathema()
        .args(["validate", "--inline", "--from", "latex", "a", "b"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("single expression"));
}

#[test]
fn single_input_with_an_output_directory_writes_inside_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("eq.tex"), "x^2").unwrap();
    std::fs::create_dir(dir.path().join("out")).unwrap();
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-t", "mathml", "-o", "out", "eq.tex"])
        .assert()
        .success();
    let written = std::fs::read_to_string(dir.path().join("out/eq.mml")).unwrap();
    assert!(written.contains("<msup>"), "{written}");

    mathema()
        .current_dir(dir.path())
        .args(["convert", "-f", "latex", "-t", "mathml", "-o", "new/", "x"])
        .assert()
        .success();
    assert!(dir.path().join("new/formula.mml").is_file());
}

#[test]
fn single_input_refuses_to_overwrite_itself() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("eq.tex"), "x^2").unwrap();
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-t", "latex", "-o", "eq.tex", "eq.tex"])
        .assert()
        .failure()
        .code(73)
        .stderr(predicate::str::contains("refusing to overwrite the input"));
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-t", "latex", "-o", ".", "eq.tex"])
        .assert()
        .failure()
        .code(73);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("eq.tex")).unwrap(),
        "x^2"
    );
}

#[cfg(feature = "raster")]
#[test]
fn render_png_to_a_pipe_still_writes_bytes() {
    // The terminal refusal is unit-tested in src/cli; a pipe is not a terminal.
    let output = mathema()
        .args(["render", "-f", "latex", "--format", "png", "x"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert!(output.starts_with(b"\x89PNG"));
}

#[cfg(feature = "render")]
#[test]
fn render_with_an_output_directory_names_the_file_after_the_input() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("eq.tex"), "x").unwrap();
    std::fs::create_dir(dir.path().join("out")).unwrap();
    mathema()
        .current_dir(dir.path())
        .args(["render", "-o", "out", "eq.tex"])
        .assert()
        .success();
    assert!(dir.path().join("out/eq.svg").is_file());
}

#[cfg(unix)]
#[test]
fn an_output_hard_linked_to_the_input_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.tex"), "x^2").unwrap();
    std::fs::hard_link(dir.path().join("a.tex"), dir.path().join("alias.mml")).unwrap();
    mathema()
        .current_dir(dir.path())
        .args([
            "convert",
            "-f",
            "latex",
            "-t",
            "mathml",
            "-o",
            "alias.mml",
            "a.tex",
        ])
        .assert()
        .failure()
        .code(73);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.tex")).unwrap(),
        "x^2"
    );
}

#[cfg(unix)]
#[test]
fn an_output_that_stdin_reads_from_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.tex");
    std::fs::write(&a, "x^2").unwrap();
    // Redirect stdin from the file itself, as `< a.tex` does.
    let output = std::process::Command::new(assert_cmd::cargo::cargo_bin("mathema"))
        .current_dir(dir.path())
        .args(["convert", "-f", "latex", "-t", "mathml", "-o", "a.tex"])
        .stdin(std::fs::File::open(&a).unwrap())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(73));
    assert!(String::from_utf8_lossy(&output.stderr).contains("stdin reads from"));
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "x^2");
}

#[test]
fn an_output_directory_through_dot_dot_is_resolved_before_creating_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.tex"), "x^2").unwrap();
    mathema()
        .current_dir(dir.path())
        .args([
            "convert", "-f", "latex", "-t", "latex", "-o", "new/../", "a.tex",
        ])
        .assert()
        .failure()
        .code(73);
    assert!(!dir.path().join("new").exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.tex")).unwrap(),
        "x^2"
    );
}

#[cfg(unix)]
#[test]
fn batch_outputs_joined_by_links_collide() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.tex"), "x").unwrap();
    std::fs::write(dir.path().join("b.tex"), "y").unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    // A dangling link: out/a.mml would write out/b.mml.
    std::os::unix::fs::symlink("b.mml", out.join("a.mml")).unwrap();
    let run = || {
        mathema()
            .current_dir(dir.path())
            .args(["convert", "-t", "mathml", "-o", "out", "a.tex", "b.tex"])
            .assert()
            .failure()
            .code(73)
            .stderr(predicate::str::contains("would both be written to"));
    };
    run();
    assert!(!out.join("b.mml").exists());
    // Two existing outputs that are hard links of one file.
    std::fs::remove_file(out.join("a.mml")).unwrap();
    std::fs::write(out.join("a.mml"), "").unwrap();
    std::fs::hard_link(out.join("a.mml"), out.join("b.mml")).unwrap();
    run();
    assert_eq!(std::fs::read_to_string(out.join("a.mml")).unwrap(), "");
}

#[test]
fn a_directory_in_place_of_an_output_is_found_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.tex"), "x").unwrap();
    std::fs::write(dir.path().join("b.tex"), "y").unwrap();
    std::fs::create_dir_all(dir.path().join("out/b.mml")).unwrap();
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-t", "mathml", "-o", "out", "a.tex", "b.tex"])
        .assert()
        .failure()
        .code(73)
        .stderr(predicate::str::contains("is a directory"));
    assert!(!dir.path().join("out/a.mml").exists());
}

#[cfg(feature = "render")]
#[test]
fn batch_render_finds_a_directory_in_place_of_an_output_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.tex"), "x").unwrap();
    std::fs::write(dir.path().join("b.tex"), "y").unwrap();
    std::fs::create_dir_all(dir.path().join("out/b.svg")).unwrap();
    mathema()
        .current_dir(dir.path())
        .args(["render", "-o", "out", "a.tex", "b.tex"])
        .assert()
        .failure()
        .code(73);
    assert!(!dir.path().join("out/a.svg").exists());
}

#[test]
fn a_missing_path_with_spaces_or_an_absolute_path_is_not_an_expression() {
    let dir = tempfile::tempdir().unwrap();
    for arg in ["./no such file.tex", "/no-such-dir-for-mathema/eq"] {
        mathema()
            .current_dir(dir.path())
            .args(["convert", "-f", "latex", "-t", "mathml", arg])
            .assert()
            .failure()
            .code(66)
            .stdout(predicate::str::is_empty());
    }
}

/// Two inputs and an output directory, for the batch-planning tests.
fn batch_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.tex"), "x^2").unwrap();
    std::fs::write(dir.path().join("b.tex"), "y").unwrap();
    std::fs::create_dir(dir.path().join("out")).unwrap();
    dir
}

fn batch_into_out(dir: &tempfile::TempDir) -> assert_cmd::assert::Assert {
    mathema()
        .current_dir(dir.path())
        .args([
            "convert", "-f", "latex", "-t", "mathml", "-o", "out", "a.tex", "b.tex",
        ])
        .assert()
}

fn names_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[cfg(unix)]
#[test]
fn an_output_that_another_needs_as_its_directory_is_refused() {
    let dir = batch_dir();
    std::os::unix::fs::symlink("a.mml/child.mml", dir.path().join("out/b.mml")).unwrap();
    batch_into_out(&dir)
        .failure()
        .code(73)
        .stderr(predicate::str::contains("each need"));
    assert_eq!(names_in(&dir.path().join("out")), ["b.mml"]);
}

#[cfg(unix)]
#[test]
fn a_fifo_among_batch_outputs_is_refused_before_writing() {
    let dir = batch_dir();
    let fifo = dir.path().join("out/b.mml");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status();
    if !made.is_ok_and(|s| s.success()) {
        return; // no mkfifo on this system
    }
    batch_into_out(&dir)
        .failure()
        .code(73)
        .stderr(predicate::str::contains("not a regular file"));
    assert_eq!(names_in(&dir.path().join("out")), ["b.mml"]);
}

#[test]
fn a_read_only_output_is_refused_before_writing() {
    let dir = batch_dir();
    let locked = dir.path().join("out/b.mml");
    std::fs::write(&locked, "kept").unwrap();
    let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&locked, permissions).unwrap();
    batch_into_out(&dir)
        .failure()
        .code(73)
        .stderr(predicate::str::contains("read-only"));
    assert_eq!(names_in(&dir.path().join("out")), ["b.mml"]);
    assert_eq!(std::fs::read_to_string(&locked).unwrap(), "kept");
}

#[test]
fn an_output_name_that_is_too_long_is_refused_before_writing() {
    let dir = batch_dir();
    // A 255-byte input name whose output extension is one byte longer.
    let long = format!("{}.um", "l".repeat(252));
    std::fs::write(dir.path().join(&long), "x").unwrap();
    mathema()
        .current_dir(dir.path())
        .args([
            "convert", "-f", "latex", "-t", "mathml", "-o", "out", "a.tex",
        ])
        .arg(&long)
        .assert()
        .failure()
        .code(73)
        .stderr(predicate::str::contains("longer than 255 bytes"));
    assert!(names_in(&dir.path().join("out")).is_empty());
}

#[test]
fn a_batch_with_a_failed_input_writes_nothing() {
    let dir = batch_dir();
    std::fs::write(dir.path().join("b.tex"), r"\frac{").unwrap();
    std::fs::write(dir.path().join("out/a.mml"), "previous").unwrap();
    mathema()
        .current_dir(dir.path())
        .args([
            "convert", "-f", "latex", "-t", "mathml", "-o", "new", "a.tex", "b.tex",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no output was written"));
    assert!(
        !dir.path().join("new").exists(),
        "the created directory is removed"
    );
    batch_into_out(&dir).failure();
    assert_eq!(names_in(&dir.path().join("out")), ["a.mml"]);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("out/a.mml")).unwrap(),
        "previous"
    );
}

/// A write that fails part way (here a file-size limit of zero blocks)
/// leaves the existing output as it was and no temporary file behind.
#[cfg(unix)]
#[test]
fn a_failed_write_keeps_the_existing_output() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.tex"), "x^2").unwrap();
    std::fs::write(dir.path().join("a.mml"), "sentinel").unwrap();
    let binary = assert_cmd::cargo::cargo_bin("mathema");
    let script = format!(
        "trap '' XFSZ; ulimit -f 0; exec '{}' convert -f latex -t mathml -o a.mml a.tex 2>/dev/null",
        binary.display()
    );
    let status = std::process::Command::new("sh")
        .current_dir(dir.path())
        .args(["-c", &script])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(74));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.mml")).unwrap(),
        "sentinel"
    );
    assert_eq!(names_in(dir.path()), ["a.mml", "a.tex"]);
}

#[cfg(all(unix, feature = "raster"))]
#[test]
fn batch_images_never_go_to_a_device() {
    let dir = batch_dir();
    std::os::unix::fs::symlink("/dev/stdout", dir.path().join("out/b.png")).unwrap();
    mathema()
        .current_dir(dir.path())
        .args([
            "render", "-f", "latex", "--format", "png", "-o", "out", "a.tex", "b.tex",
        ])
        .assert()
        .failure()
        .code(73)
        .stdout(predicate::str::is_empty());
    assert_eq!(names_in(&dir.path().join("out")), ["b.png"]);
}

/// The output directory is created at its resolved path, so a dangling
/// link elsewhere in the plan does not gain a directory to rename onto.
#[cfg(unix)]
#[test]
fn the_output_directory_is_created_where_the_plan_resolved_it() {
    let dir = batch_dir();
    std::fs::write(dir.path().join("c.tex"), "z").unwrap();
    std::fs::write(dir.path().join("out/a.mml"), "sentinel").unwrap();
    std::os::unix::fs::symlink("../pending", dir.path().join("out/b.mml")).unwrap();
    mathema()
        .current_dir(dir.path())
        .args([
            "convert",
            "-f",
            "latex",
            "-t",
            "mathml",
            "-o",
            "pending/../out/",
        ])
        .args(["a.tex", "b.tex", "c.tex"])
        .assert()
        .success();
    assert!(
        dir.path().join("pending").is_file(),
        "b.mml's link target is written"
    );
    assert!(dir.path().join("out/c.mml").is_file());
}

#[test]
fn a_failed_conversion_removes_the_directories_the_run_created() {
    let dir = batch_dir();
    std::fs::write(dir.path().join("b.tex"), r"\frac{").unwrap();
    for output in ["step/../actual/", "step/nested/"] {
        mathema()
            .current_dir(dir.path())
            .args([
                "convert", "-f", "latex", "-t", "mathml", "-o", output, "a.tex", "b.tex",
            ])
            .assert()
            .failure()
            .code(65);
        assert!(!dir.path().join("step").exists(), "{output}");
        assert!(!dir.path().join("actual").exists(), "{output}");
    }
}

#[test]
fn an_overlong_directory_name_is_refused_before_creating_anything() {
    let dir = batch_dir();
    let output = format!("step/{}/", "l".repeat(256));
    mathema()
        .current_dir(dir.path())
        .args([
            "convert", "-f", "latex", "-t", "mathml", "-o", &output, "a.tex", "b.tex",
        ])
        .assert()
        .failure()
        .code(73)
        .stderr(predicate::str::contains("longer than 255 bytes"));
    assert!(!dir.path().join("step").exists());
}

/// Names that a case- or normalization-insensitive file system would make
/// one file are refused everywhere, without touching any directory.
#[test]
fn names_that_differ_only_in_case_are_refused_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    for (sub, name) in [("x", "Stra\u{df}e.tex"), ("y", "STRASSE.tex")] {
        std::fs::create_dir(dir.path().join(sub)).unwrap();
        std::fs::write(dir.path().join(sub).join(name), "x").unwrap();
    }
    std::fs::create_dir(dir.path().join("out")).unwrap();
    let times = |dir: &std::path::Path| {
        ["x", "y", "out"].map(|d| std::fs::metadata(dir.join(d)).unwrap().modified().unwrap())
    };
    let before = times(dir.path());
    mathema()
        .current_dir(dir.path())
        .args(["convert", "-f", "latex", "-t", "mathml", "-o", "out"])
        .args(["x/Stra\u{df}e.tex", "y/STRASSE.tex"])
        .assert()
        .failure()
        .code(73)
        .stderr(predicate::str::contains("only in case"));
    assert_eq!(times(dir.path()), before);
    assert!(names_in(&dir.path().join("out")).is_empty());
}

/// A child process killed when the test ends, even when an assertion fails.
#[cfg(unix)]
struct KillOnDrop(std::process::Child);

#[cfg(unix)]
impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Start a batch of `a.tex` and the FIFO `b.tex` into `new/` under `sh`
/// (with `prelude` run first), and wait until the first output is staged
/// while the second input blocks. `None` when there is no `mkfifo`.
#[cfg(unix)]
fn start_blocked_batch(dir: &tempfile::TempDir, prelude: &str) -> Option<KillOnDrop> {
    let fifo = dir.path().join("b.tex");
    std::fs::remove_file(&fifo).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&fifo).status();
    if !made.is_ok_and(|s| s.success()) {
        return None;
    }
    let script = format!(
        "{prelude} exec '{}' convert -f latex -t mathml -o new/ a.tex b.tex",
        assert_cmd::cargo::cargo_bin("mathema").display()
    );
    let child = KillOnDrop(
        std::process::Command::new("sh")
            .current_dir(dir.path())
            .args(["-c", &script])
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    let new = dir.path().join("new");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !(new.is_dir() && !names_in(&new).is_empty()) {
        assert!(
            std::time::Instant::now() < deadline,
            "the first output was never staged"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Some(child)
}

#[cfg(unix)]
fn send(child: &KillOnDrop, signal: &str) {
    std::process::Command::new("kill")
        .args([signal, &child.0.id().to_string()])
        .status()
        .unwrap();
}

/// SIGTERM while the second input is pending removes the first staged
/// output and the directory the run created, then ends the run by SIGTERM.
#[cfg(unix)]
#[test]
fn an_interrupted_batch_leaves_no_staged_files() {
    use std::os::unix::process::ExitStatusExt as _;
    let dir = batch_dir();
    let Some(mut child) = start_blocked_batch(&dir, "") else {
        return; // no mkfifo on this system
    };
    send(&child, "-TERM");
    let status = child.0.wait().unwrap();
    assert_eq!(status.signal(), Some(15), "{status:?}");
    assert!(
        !dir.path().join("new").exists(),
        "the staged file and new directory are removed"
    );
}

/// A signal the CLI was started with ignored (`nohup`) stays ignored.
#[cfg(unix)]
#[test]
fn an_ignored_hangup_does_not_stop_the_run() {
    let dir = batch_dir();
    let Some(mut child) = start_blocked_batch(&dir, "trap '' HUP;") else {
        return; // no mkfifo on this system
    };
    send(&child, "-HUP");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(
        child.0.try_wait().unwrap().is_none(),
        "SIGHUP stopped the run"
    );
    std::fs::write(dir.path().join("b.tex"), "y").unwrap();
    let status = child.0.wait().unwrap();
    assert!(status.success(), "{status:?}");
    assert_eq!(names_in(&dir.path().join("new")), ["a.mml", "b.mml"]);
}

/// A destination directory the user cannot write to is refused before any
/// conversion, not after.
#[cfg(unix)]
#[test]
fn a_read_only_output_directory_is_refused_before_converting() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = batch_dir();
    let out = dir.path().join("out");
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o555)).unwrap();
    // Without write permission checks (as root) there is nothing to test.
    let writable = std::fs::write(out.join("probe"), "").is_ok();
    if !writable {
        batch_into_out(&dir)
            .failure()
            .code(73)
            .stderr(predicate::str::contains("not writable"));
    }
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A single image written to a FIFO reaches the reader already waiting on
/// it: nothing opens the FIFO before the write.
#[cfg(all(unix, feature = "raster"))]
#[test]
fn a_single_image_reaches_a_fifo_reader() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("image.png");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status();
    if !made.is_ok_and(|s| s.success()) {
        return; // no mkfifo on this system
    }
    let (sender, received) = std::sync::mpsc::channel();
    let read_path = fifo.clone();
    std::thread::spawn(move || {
        let _ = sender.send(std::fs::read(read_path));
    });
    let mut child = KillOnDrop(
        std::process::Command::new(assert_cmd::cargo::cargo_bin("mathema"))
            .args(["render", "-f", "latex", "--format", "png", "--inline", "-o"])
            .arg(&fifo)
            .arg("x^2")
            .spawn()
            .unwrap(),
    );
    let bytes = received
        .recv_timeout(std::time::Duration::from_secs(30))
        .unwrap()
        .unwrap();
    assert!(child.0.wait().unwrap().success());
    assert!(bytes.starts_with(b"\x89PNG"), "{} bytes", bytes.len());
}

#[cfg(feature = "raster")]
#[test]
fn render_cli_fits_width_and_area_before_enforcing_encoded_bytes() {
    let args = [
        "render",
        "--from",
        "latex",
        "--format",
        "png",
        "--font-size",
        "100",
        "--max-pixels",
        "250000",
        r"\rule{99.84em}{.84em}",
    ];
    let output = mathema()
        .args(args)
        .assert()
        .success()
        .stderr(predicate::str::contains("to 5000 px"));
    let png = &output.get_output().stdout;
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 5000);
    assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 50);
    mathema()
        .args(args)
        .args(["--max-output-bytes", "1"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--max-output-bytes"));
}

#[cfg(feature = "raster")]
#[test]
fn render_scale_and_automatic_width_fit() {
    let png = |scale: &str| {
        let output = mathema()
            .args([
                "render", "--format", "png", "--scale", scale, "--from", "latex", "x^2",
            ])
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        u32::from_be_bytes(output[16..20].try_into().unwrap())
    };
    assert!((i64::from(png("2")) - 2 * i64::from(png("1"))).abs() <= 1);
    mathema()
        .args(["render", "--format", "png", "--scale", "0", "x"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("scale must be finite"));
    mathema()
        .args(["render", "--format", "png", "--from", "latex"])
        .write_stdin(vec!["x"; 400].join("+"))
        .assert()
        .success()
        .stderr(predicate::str::contains("downscaled raster"));
}

#[cfg(feature = "render")]
#[test]
fn default_render_names_and_annotates_the_formula() {
    let svg = mathema()
        .args(["render", "--from", "latex", "x^2"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let doc = roxmltree::Document::parse(std::str::from_utf8(&svg).unwrap()).unwrap();
    assert_eq!(doc.root_element().attribute("role"), Some("img"));
    assert_eq!(
        doc.descendants()
            .find(|n| n.has_tag_name("title"))
            .unwrap()
            .text(),
        Some("x^2")
    );
    assert_eq!(
        doc.descendants()
            .find(|n| n.has_tag_name("annotation"))
            .unwrap()
            .text(),
        Some("x^2")
    );
}

#[cfg(feature = "render")]
#[test]
fn cli_can_omit_svg_source_metadata() {
    for args in [
        vec!["render", "--format", "svg"],
        vec!["convert", "--to", "svg"],
    ] {
        for mode in ["text", "standalone"] {
            let out = Command::cargo_bin("mathema")
                .unwrap()
                .args(&args)
                .args([
                    "--from",
                    "latex",
                    "--svg-mode",
                    mode,
                    "--no-source-metadata",
                    "x^2",
                ])
                .assert()
                .success();
            let svg = std::str::from_utf8(&out.get_output().stdout).unwrap();
            assert!(!svg.contains("<annotation") && !svg.contains("<title>"));
        }
    }
}

#[cfg(feature = "render")]
#[test]
fn cli_generates_tex_for_mathml_only_on_request() {
    for args in [["render", "--format", "svg"], ["convert", "--to", "svg"]] {
        for metadata in [None, Some("tex"), Some("none")] {
            let mut command = mathema();
            command.args(args).args(["--from", "mathml"]);
            if let Some(value) = metadata {
                command.args(["--source-metadata", value]);
            }
            let out = command.arg("<math><mi>x</mi></math>").assert().success();
            let svg = std::str::from_utf8(&out.get_output().stdout).unwrap();
            let doc = roxmltree::Document::parse(svg).unwrap();
            assert_eq!(
                doc.root_element().attribute("role"),
                (metadata != Some("none")).then_some("img")
            );
            let annotation = doc.descendants().find(|n| n.has_tag_name("annotation"));
            assert_eq!(
                annotation.and_then(|n| n.text()),
                (metadata == Some("tex")).then_some("x")
            );
        }
    }
}

#[cfg(feature = "render")]
#[test]
fn staged_batch_svgs_use_the_requested_scale_and_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let formulas = [
        ("a", "<math><mi>x</mi></math>"),
        ("b", "<math><mi>y</mi></math>"),
    ];
    for (name, mathml) in formulas {
        std::fs::write(dir.path().join(format!("{name}.mml")), mathml).unwrap();
    }
    for (args, size, annotate) in [
        (
            &["render", "--scale", "2", "--source-metadata", "tex"][..],
            32.,
            true,
        ),
        (
            &["convert", "--to", "svg", "--no-source-metadata"][..],
            16.,
            false,
        ),
    ] {
        mathema()
            .current_dir(dir.path())
            .args(args)
            .args(["--svg-mode", "text", "-o", "out", "a.mml", "b.mml"])
            .assert()
            .success();
        let options =
            mathema::SvgOptions::new(mathema::RenderOptions::default().with_font_size_px(size))
                .with_source_metadata(annotate);
        for (name, mathml) in formulas {
            let expected = mathema::from_mathml(mathml)
                .unwrap()
                .to_svg_text_with_svg_options(&options)
                .unwrap();
            let path = dir.path().join("out").join(format!("{name}.svg"));
            assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
        }
    }
}

#[cfg(feature = "raster")]
#[test]
fn png_warns_once_for_each_missing_character() {
    for flag in [None, Some("--diagnostics")] {
        let out = Command::cargo_bin("mathema")
            .unwrap()
            .args(["render", "--format", "png", "--from", "latex"])
            .args(flag)
            .arg(r"\text{中中😀中😀}")
            .assert()
            .success();
        let err = std::str::from_utf8(&out.get_output().stderr).unwrap();
        for code in ["U+4E2D", "U+1F600"] {
            assert_eq!(err.matches(code).count(), 1, "{err}");
        }
    }
}

#[test]
fn convert_ignore_color_discards_colors() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "mathml",
            "--ignore-color",
            r"\color{red}{x}+\colorbox{blue}{$y$}",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("<mi>x</mi>"))
        .stdout(predicate::str::contains("color").not());
}

#[cfg(feature = "render")]
#[test]
fn render_ignore_color_discards_colors() {
    mathema()
        .args([
            "render",
            "--from",
            "latex",
            "--ignore-color",
            "--source-metadata",
            "none",
            r"\textcolor{red}{x}",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("#ff0000").not())
        .stdout(predicate::str::contains("red").not());
}

#[cfg(feature = "raster")]
#[test]
fn render_png_compression_is_selectable() {
    let png = |compression: &str| {
        mathema()
            .args([
                "render",
                "--from",
                "latex",
                "--format",
                "png",
                "--png-compression",
                compression,
                r"\frac{a}{b}+\sqrt{x}",
            ])
            .assert()
            .success()
            .get_output()
            .stdout
            .clone()
    };
    let balanced = png("balanced");
    assert!(balanced.starts_with(b"\x89PNG"));
    assert!(png("none").len() > balanced.len());
    assert_eq!(png("6:none"), balanced);
    assert_ne!(png("6:adaptive"), balanced);
    mathema()
        .args([
            "render",
            "--from",
            "latex",
            "--format",
            "png",
            "--png-compression",
            "10:none",
            "x",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("PNG compression"));
}

#[test]
fn convert_function_intent_marks_applications() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "mathml",
            "--function-intent",
            r"\operatorname{foo} x",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            r#"<mrow intent="$f:function($x)">"#,
        ));
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "mathml",
            r"\operatorname{foo} x",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("intent").not());
}

#[test]
fn convert_function_intent_requires_mathml_output() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "latex",
            "--function-intent",
            r"\operatorname{foo} x",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "--function-intent requires --to mathml",
        ));
}

#[test]
fn convert_function_intent_conflicts_with_the_standard_profile() {
    mathema()
        .args([
            "convert",
            "--from",
            "latex",
            "--to",
            "mathml",
            "--mathml-profile",
            "standard",
            "--function-intent",
            r"\operatorname{foo} x",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "conflicts with --mathml-profile standard",
        ));
}
