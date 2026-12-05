use mathema::AstArena;
use mathema::Config;
use mathema::error::{Error, LimitKind, Strictness};
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;

const HUGE_REPETITION: &str = r"\begin{array}{*{18446744073709551615}{c}}a\end{array}";

#[test]
fn array_column_repetition_is_bounded_in_both_strictness_modes() {
    for strictness in [Strictness::Strict, Strictness::Lenient] {
        let config = Config::default().with_strictness(strictness);
        let result = LatexReader::parse_compact(HUGE_REPETITION, &config);
        assert!(
            matches!(
                result,
                Err(Error::LimitExceeded {
                    kind: LimitKind::ListLength,
                    ..
                })
            ),
            "oversized array preamble must remain a typed fatal limit error in {strictness:?}"
        );
    }
}

#[test]
fn overflowing_array_column_count_is_a_typed_limit_error() {
    let input = r"\begin{array}{*{999999999999999999999999999999999999999}{c}}a\end{array}";
    assert!(matches!(
        LatexReader::parse_compact(input, &Config::default()),
        Err(Error::LimitExceeded {
            kind: LimitKind::ListLength,
            ..
        })
    ));
}

#[test]
fn heap_entry_point_preserves_array_limit_errors() {
    for strictness in [Strictness::Strict, Strictness::Lenient] {
        let config = Config::default().with_strictness(strictness);
        let result = LatexReader::parse(HUGE_REPETITION, &config);
        assert!(matches!(
            result,
            Err(Error::LimitExceeded {
                kind: LimitKind::ListLength,
                ..
            })
        ));
    }
}

#[test]
fn empty_array_column_repetition_does_not_iterate_the_count() {
    let input = r"\begin{array}{*{18446744073709551615}{}}a\end{array}";
    let result = LatexReader::parse_compact(input, &Config::default());
    assert!(
        result.is_ok(),
        "empty repetition has no columns to materialize"
    );
}

#[test]
fn ordinary_nested_array_repetition_still_parses() {
    let input = r"\begin{array}{l*{2}{cr}}a&b&c\end{array}";
    assert!(LatexReader::parse_compact(input, &Config::default()).is_ok());
}

#[test]
fn terminal_separator_does_not_reject_a_row_at_the_next_row_budget() {
    // Before terminal separators were recognized before parsing their phantom
    // row, this valid row was compared with MAX_CHILDREN / 2 and rejected.
    let cells = AstArena::MAX_CHILDREN / 2 + 1;
    let mut input = String::with_capacity(cells * 2 + 32);
    input.push_str(r"\begin{array}{c}");
    input.push('a');
    for _ in 1..cells {
        input.push('&');
    }
    input.push_str(r"\\\end{array}");

    assert!(
        LatexReader::parse_compact(&input, &Config::default()).is_ok(),
        "terminal row separator must not consume the next-row child budget"
    );
}

#[test]
fn nested_array_column_repetition_has_a_depth_bound() {
    let mut spec = String::from("c");
    for _ in 0..=128 {
        spec = format!("*{{1}}{{{spec}}}");
    }
    let input = format!(r"\begin{{array}}{{{spec}}}a\end{{array}}");
    for strictness in [Strictness::Strict, Strictness::Lenient] {
        let config = Config::default().with_strictness(strictness);
        let result = LatexReader::parse_compact(&input, &config);
        assert!(
            matches!(
                result,
                Err(Error::LimitExceeded {
                    kind: LimitKind::Depth,
                    ..
                })
            ),
            "deeply nested repetition must be rejected before recursive stack growth in {strictness:?}"
        );
    }
}

#[test]
fn latex_parser_depth_limit_is_fatal_during_lenient_recovery() {
    let input = format!("{}x{}", "{".repeat(130), "}".repeat(130));
    for strictness in [Strictness::Strict, Strictness::Lenient] {
        let config = Config::default().with_strictness(strictness);
        let result = LatexReader::parse_compact(&input, &config);
        assert!(
            matches!(
                result,
                Err(Error::LimitExceeded {
                    kind: LimitKind::Depth,
                    ..
                })
            ),
            "parser recursion must remain a typed fatal limit in {strictness:?}"
        );
    }
}

#[test]
fn nested_fraction_source_is_rejected_before_preprocessing_recurses() {
    let mut input = String::new();
    for _ in 0..150 {
        input.push_str(r"\frac{");
    }
    input.push('x');
    for _ in 0..150 {
        input.push_str("}{1}");
    }
    for strictness in [Strictness::Strict, Strictness::Lenient] {
        let result =
            LatexReader::parse_compact(&input, &Config::default().with_strictness(strictness));
        assert!(
            matches!(
                result,
                Err(Error::LimitExceeded {
                    kind: LimitKind::Depth,
                    ..
                })
            ),
            "nested source must fail before preprocessing recursion in {strictness:?}: {result:?}"
        );
    }
}

#[test]
fn source_preflight_ignores_comments_verbatim_and_text_braces() {
    let braces = format!("{}x{}", "{".repeat(150), "}".repeat(150));
    let cases = [
        format!("x % {braces}\n+y"),
        format!(r"\verb|{braces}|+y"),
        format!(r"\text{{{braces}}}+y"),
    ];
    for input in cases {
        assert!(
            LatexReader::parse_compact(&input, &Config::default()).is_ok(),
            "literal regions should not count as recursive math groups"
        );
    }
}

#[test]
fn malformed_scoped_recovery_stays_within_node_budget() {
    let input = r"\rm {\frac{a}{b}";
    let lenient = Config::default().with_strictness(Strictness::Lenient);
    let recovered = LatexReader::parse_compact(input, &lenient);
    assert!(recovered.is_ok());
    let diagnostics = &recovered.unwrap().diagnostics;
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("skipped unexpected character"))
    );

    // A retry cannot reset the arena's accounting and manufacture another
    // recovery tree past the configured ceiling.
    let guarded = LatexReader::parse_compact(input, &lenient.with_max_nodes(Some(13)));
    assert!(matches!(
        guarded,
        Err(Error::LimitExceeded {
            kind: LimitKind::Nodes,
            limit: 13,
            ..
        })
    ));

    // Repeated failed suffix scans stop at the linear recovery budget while
    // retaining the unread source as text.
    let budget_input = "\\rm ".repeat(70) + "{";
    let bounded = LatexReader::parse_compact(&budget_input, &lenient).unwrap();
    assert!(
        bounded
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("recovery work limit reached"))
    );
}

/// The groups the LaTeX writer adds (`{{}_{b}^{a}\mathord{…}}` for leading
/// scripts, `\mathord{\text{…}}` for an undefined command) can take a tree
/// the reader read to past its depth limit. Then the write fails with that
/// limit; whatever it writes reads back, on the path `fuzz_latex_roundtrip`
/// checks.
#[test]
fn latex_output_reads_back_within_the_depth_limit() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(output_reads_back_within_the_depth_limit)
        .unwrap()
        .join()
        .unwrap();
}

fn output_reads_back_within_the_depth_limit() {
    use mathema::ast::normalize::normalize_compact_expr;
    use mathema::ast::validate_compact_depth_with;
    use mathema::writer::Writer;
    use mathema::writer::latex::LatexWriter;
    let config = Config::default();
    let nested = |open: &str, middle: &str, close: &str, depth: usize| {
        format!("{}{middle}{}", open.repeat(depth), close.repeat(depth))
    };
    let mut refused = 0;
    for (open, middle, close) in [
        (r"\prescript{a}{b}{", "x", "}"),
        (r"\sqrt{", r"\foo", "}"),
        (r"\sqrt{", r"x\right)", "}"),
        (
            r"\begin{pmatrix}\operatorname{f}\left(",
            r"\begin{pmatrix}\operatorname{f}Xleft(x\right)\end{pmatrix}",
            r"\right)\end{pmatrix}",
        ),
    ] {
        for depth in [16, 30, 31, 42, 43, 62, 63, 64, 100, 126] {
            let source = nested(open, middle, close, depth);
            let Ok(mut parsed) = LatexReader::parse_compact(&source, &config) else {
                continue;
            };
            let limit = config.effective_max_depth();
            if validate_compact_depth_with(&parsed.expr.arena, parsed.expr.roots, limit).is_err()
                || normalize_compact_expr(&mut parsed.expr).is_err()
            {
                continue;
            }
            match LatexWriter::write_compact(&parsed.expr, &config) {
                Ok(written) => {
                    let again = LatexReader::parse_compact(&written, &config);
                    assert!(again.is_ok(), "{depth} {open}: {again:?}");
                },
                Err(error) => {
                    assert!(
                        matches!(
                            error,
                            Error::LimitExceeded {
                                kind: LimitKind::OutputDepth,
                                ..
                            }
                        ),
                        "{depth} {open}: {error}"
                    );
                    refused += 1;
                },
            }
        }
    }
    // Some trees the reader read are written past its limit.
    assert!(refused > 0);
}

/// The depth check reads the output back without the size and node limits,
/// so an output past the default ones, written for a caller that raised them,
/// is still checked.
#[test]
fn latex_read_back_depth_is_checked_past_the_default_limits() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(read_back_depth_past_the_default_limits)
        .unwrap()
        .join()
        .unwrap();
}

fn read_back_depth_past_the_default_limits() {
    let deep = format!("{}x{}", r"\prescript{a}{b}{".repeat(64), "}".repeat(64));
    // Over 4 MiB and over a million nodes, in rows short enough to read.
    let wide = format!(r"\mathord{{{}x}}", "x+".repeat(20_000)).repeat(110);
    let config = Config::default()
        .with_max_input_bytes(None)
        .with_max_nodes(None);
    let error = mathema::convert_with(
        &format!("{deep}{wide}"),
        mathema::Format::LaTeX,
        mathema::Format::LaTeX,
        &config,
    )
    .unwrap_err();
    assert!(
        matches!(
            error,
            Error::LimitExceeded {
                kind: LimitKind::OutputDepth,
                ..
            }
        ),
        "{error}"
    );
}
