#![cfg(feature = "cli")]

use assert_cmd::cargo_bin_cmd;
use predicates::prelude::*;

#[test]
fn mathml_standard_profile_applies_to_binary_mtef() {
    cargo_bin_cmd!("mathema")
        .args([
            "convert",
            "--mtef-binary",
            "--to",
            "mathml",
            "--mathml-profile",
            "standard",
            "tests/fixtures/mtef/v5-plus-minus.bin",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("<math"))
        .stdout(predicate::str::contains("data-").not());
}

#[test]
fn convert_binary_mtef_file() {
    cargo_bin_cmd!("mathema")
        .args([
            "convert",
            "--from",
            "mtef",
            "--mtef-binary",
            "--to",
            "latex",
            "tests/fixtures/mtef/v5-plus-minus.bin",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(r"2k\pi\pm \frac{\pi}{2}"));
}

#[test]
fn convert_binary_mtef_stdin_accepts_non_utf8_bytes() {
    let bytes = std::fs::read("tests/fixtures/mtef/v5-plus-minus.bin").unwrap();
    cargo_bin_cmd!("mathema")
        .args([
            "convert",
            "--from",
            "mtef",
            "--mtef-binary",
            "--to",
            "latex",
        ])
        .write_stdin(bytes)
        .assert()
        .success()
        .stdout(predicate::str::contains(r"2k\pi\pm \frac{\pi}{2}"));
}

#[test]
fn binary_mtef_rejects_incompatible_source_format() {
    cargo_bin_cmd!("mathema")
        .args([
            "convert",
            "--mtef-binary",
            "--from",
            "latex",
            "--to",
            "latex",
            "tests/fixtures/mtef/v5-plus-minus.bin",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("cannot be combined"));
}

#[test]
fn binary_mtef_implies_source_format() {
    cargo_bin_cmd!("mathema")
        .args([
            "convert",
            "--mtef-binary",
            "--to",
            "latex",
            "tests/fixtures/mtef/v5-plus-minus.bin",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(r"2k\pi\pm \frac{\pi}{2}"));
}

#[test]
fn convert_binary_mtef_batch_writes_each_output() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.mtef");
    let second = dir.path().join("second.mtef");
    let output = dir.path().join("out");
    let bytes = std::fs::read("tests/fixtures/mtef/v5-plus-minus.bin").unwrap();
    std::fs::write(&first, &bytes).unwrap();
    std::fs::write(&second, &bytes).unwrap();

    cargo_bin_cmd!("mathema")
        .args([
            "convert",
            "--from",
            "mtef",
            "--mtef-binary",
            "--to",
            "latex",
            "--output",
            output.to_str().unwrap(),
            first.to_str().unwrap(),
            second.to_str().unwrap(),
        ])
        .assert()
        .success();
    assert!(
        std::fs::read_to_string(output.join("first.tex"))
            .unwrap()
            .contains(r"2k\pi\pm \frac{\pi}{2}")
    );
    assert!(
        std::fs::read_to_string(output.join("second.tex"))
            .unwrap()
            .contains(r"2k\pi\pm \frac{\pi}{2}")
    );
}

#[test]
fn validate_binary_mtef_file() {
    cargo_bin_cmd!("mathema")
        .args([
            "validate",
            "--from",
            "mtef",
            "--mtef-binary",
            "tests/fixtures/mtef/v5-plus-minus.bin",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("valid (Mtef)"));
}

#[test]
fn omml_dialect_word_preserves_mtef_size() {
    cargo_bin_cmd!("mathema")
        .args([
            "convert",
            "--mtef-binary",
            "--from",
            "mtef",
            "--to",
            "omml",
            "--omml-dialect",
            "word",
            "tests/fixtures/mtef/govdocs-v5-size-points.bin",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(r#"<w:sz w:val="24"/>"#));
}
