use mathema::{
    Config, Error, Format, OutputLimits, RequestControl, convert_with_control,
    convert_with_control_and_limits, from_latex, from_latex_with_control,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, atomic::AtomicBool};
use std::thread;

#[path = "support/allocations.rs"]
mod allocations;

#[test]
fn mathml_observes_cancellation_during_emission() {
    let parsed = from_latex(&"x+".repeat(2048)).unwrap();
    let baseline = RequestControl::new();
    let output = baseline.scope(|| parsed.to_mathml()).unwrap();
    assert!(output.len() > 4096);

    let control = RequestControl::new();
    thread_local! {
        static CANCEL: std::cell::Cell<Option<Arc<AtomicBool>>> = const { std::cell::Cell::new(None) };
    }
    thread_local! { static LARGEST: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
    let result = control.scope(|| {
        CANCEL.set(Some(control.cancellation_handle()));
        // Cancel as the already-running writer grows its output buffer. This
        // exercises mid-write cancellation independently of thread scheduling.
        let result = allocations::observe(
            |layout, size| {
                if !allocations::large_byte_buffer(layout, size) {
                    return;
                }
                LARGEST.set(LARGEST.get().max(size));
                if size >= 8192
                    && let Some(flag) = CANCEL.take()
                {
                    flag.store(true, std::sync::atomic::Ordering::Release);
                }
            },
            || parsed.to_mathml(),
        );
        // Check the writer's result before the scope's exit checkpoint.
        assert!(matches!(result, Err(Error::RequestCancelled)));
        Ok(())
    });
    assert!(matches!(result, Err(Error::RequestCancelled)));
    assert_eq!(
        LARGEST.get(),
        8192,
        "the cancelled writer grew the buffer again"
    );
    assert!(control.work() > 0 && control.work() < baseline.work() / 2);
}

#[test]
fn a_zero_work_budget_stops_each_reader_at_a_checkpoint() {
    let control = RequestControl::with_max_work(0);
    let result = convert_with_control(
        "x + y",
        Format::LaTeX,
        Format::MathML,
        &Config::default(),
        &control,
    );
    assert!(matches!(
        result,
        Err(Error::LimitExceeded {
            kind: mathema::LimitKind::Work,
            limit: 0,
            ..
        })
    ));
}

#[test]
fn cancellation_is_shared_without_affecting_an_uncontrolled_request() {
    let control = RequestControl::new();
    control.cancel();
    let cancelled = from_latex_with_control("x", &Config::default(), &control);
    assert!(matches!(cancelled, Err(Error::RequestCancelled)));

    let ordinary = mathema::from_latex("x").unwrap().to_mathml().unwrap();
    assert!(ordinary.contains("<mi>x</mi>"));
}

#[test]
fn controlled_builder_can_complete_and_reports_work() {
    let control = RequestControl::with_max_work(100);
    let parsed = from_latex_with_control("x+y", &Config::default(), &control).unwrap();
    assert!(control.work() > 0);
    assert!(parsed.to_mathml().unwrap().contains("<mi>x</mi>"));
}

#[test]
fn compact_normalization_consumes_controlled_work() {
    let parsed = mathema::from_latex("x+y+z").unwrap();
    let mut compact = parsed.compact_expr().clone();
    let control = RequestControl::with_max_work(0);
    let result = control.scope(|| mathema::ast::normalize::normalize_compact_expr(&mut compact));
    assert!(matches!(
        result,
        Err(Error::LimitExceeded {
            kind: mathema::LimitKind::Work,
            limit: 0,
            ..
        })
    ));
}

#[test]
fn mathml_charges_xml_events_inside_foreign_wrappers() {
    let xml = format!("<html xmlns='urn:host'>{}</html>", "<p/>".repeat(100));
    let control = RequestControl::with_max_work(40);
    assert!(matches!(
        control.scope(|| mathema::from_mathml(&xml)),
        Err(Error::LimitExceeded {
            kind: mathema::LimitKind::Work,
            limit: 40,
            ..
        })
    ));
    assert!(mathema::from_mathml(&xml).is_ok());
}

#[test]
fn every_reader_has_a_work_checkpoint() {
    let mtef = mathema::from_latex("x").unwrap().to_mtef().unwrap();
    let inputs = [
        (Format::LaTeX, "x+y".to_owned()),
        (Format::MathML, "<math><mi>x</mi></math>".to_owned()),
        (
            Format::Omml,
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:r><m:t>x</m:t></m:r></m:oMath>"#.to_owned(),
        ),
        (Format::UnicodeMath, "x+y".to_owned()),
        (Format::Mtef, mtef),
    ];
    for (format, input) in inputs {
        let control = RequestControl::with_max_work(1);
        let result =
            convert_with_control(&input, format, Format::MathML, &Config::default(), &control);
        assert!(
            matches!(
                result,
                Err(Error::LimitExceeded {
                    kind: mathema::LimitKind::Work,
                    ..
                })
            ),
            "{format:?} did not consume more than one work unit: {result:?}"
        );
    }
}

#[test]
fn parsed_text_writers_charge_emission_and_observe_cancellation() {
    use mathema::ConvertResult;
    type Writer = fn(&ConvertResult) -> mathema::Result<String>;
    let writers: [Writer; 5] = [
        ConvertResult::to_mathml,
        ConvertResult::to_latex,
        ConvertResult::to_omml,
        ConvertResult::to_unicode_math,
        ConvertResult::to_mtef,
    ];
    let parsed = from_latex(&"x+".repeat(100)).unwrap();
    for write in writers {
        // Warm normalization caches so their first-use work cannot mask a
        // missing checkpoint in the writer.
        let expected = write(&parsed).unwrap();
        let control = RequestControl::new();
        assert_eq!(control.scope(|| write(&parsed)).unwrap(), expected);
        assert!(control.work() > 1);

        let short = RequestControl::with_max_work(1);
        assert!(matches!(
            short.scope(|| write(&parsed)),
            Err(Error::LimitExceeded {
                kind: mathema::LimitKind::Work,
                limit: 1,
                ..
            })
        ));
        let cancelled = control.scope(|| {
            control.cancel();
            // Observe cancellation inside the writer, before scope's final check.
            assert!(matches!(write(&parsed), Err(Error::RequestCancelled)));
            Ok(())
        });
        assert!(matches!(cancelled, Err(Error::RequestCancelled)));
    }
}

#[test]
fn controlled_text_writers_charge_work_during_emission() {
    let input = "x+".repeat(1_000);
    for target in [
        Format::LaTeX,
        Format::MathML,
        Format::Omml,
        Format::UnicodeMath,
    ] {
        let control = RequestControl::with_max_work(5_000);
        let result =
            convert_with_control(&input, Format::LaTeX, target, &Config::default(), &control);
        assert!(
            matches!(
                result,
                Err(Error::LimitExceeded {
                    kind: mathema::LimitKind::Work,
                    limit: 5_000,
                    ..
                })
            ),
            "{target:?} completed without charging emission work: {result:?}"
        );
        assert_eq!(control.work(), 5_000, "{target:?}");
    }
}

#[test]
fn controlled_direct_writer_charges_compact_validation() {
    use mathema::writer::Writer;
    use mathema::writer::mathml::MathmlWriter;

    let parsed = mathema::from_latex("x+y+z").unwrap();
    let control = RequestControl::with_max_work(0);
    let result =
        control.scope(|| MathmlWriter::write_compact(parsed.compact_expr(), &Config::default()));
    assert!(matches!(
        result,
        Err(Error::LimitExceeded {
            kind: mathema::LimitKind::Work,
            limit: 0,
            ..
        })
    ));
}

#[test]
fn one_shot_control_carries_cancellation_and_output_limits_through_emission() {
    let control = RequestControl::with_max_work(10_000);
    let error = convert_with_control_and_limits(
        r"\frac{a^2+b^2}{c^2+d^2}",
        Format::LaTeX,
        Format::MathML,
        &Config::default(),
        &control,
        &OutputLimits::with_max_bytes(32),
    )
    .unwrap_err();
    assert!(matches!(error, Error::OutputLimit { limit: 32, .. }));

    let cancelled = RequestControl::new();
    cancelled.cancel();
    let error = convert_with_control_and_limits(
        "x",
        Format::LaTeX,
        Format::Omml,
        &Config::default(),
        &cancelled,
        &OutputLimits::unlimited(),
    )
    .unwrap_err();
    assert!(matches!(error, Error::RequestCancelled));

    let output_cancelled = Arc::new(AtomicBool::new(true));
    let error = convert_with_control_and_limits(
        "x",
        Format::LaTeX,
        Format::MathML,
        &Config::default(),
        &RequestControl::new(),
        &OutputLimits::unlimited().with_cancellation(output_cancelled),
    )
    .unwrap_err();
    assert!(matches!(error, Error::RequestCancelled));

    let error = convert_with_control_and_limits(
        "x+y",
        Format::LaTeX,
        Format::UnicodeMath,
        &Config::default(),
        &RequestControl::new(),
        &OutputLimits::with_max_bytes(1),
    )
    .unwrap_err();
    assert!(matches!(error, Error::OutputLimit { limit: 1, .. }));

    #[cfg(feature = "render")]
    {
        let error = convert_with_control_and_limits(
            "x",
            Format::LaTeX,
            Format::Svg,
            &Config::default(),
            &RequestControl::new(),
            &OutputLimits::with_max_bytes(1),
        )
        .unwrap_err();
        assert!(matches!(error, Error::OutputLimit { limit: 1, .. }));
    }
}

#[test]
fn bounded_one_shot_keeps_pre_normalization_loss_diagnostics() {
    let config = Config::default();
    let control = RequestControl::with_max_work(100_000);
    let legacy = mathema::convert_with_config_and_diagnostics(
        r"\color{red}{x}",
        Format::LaTeX,
        Format::Omml,
        &config,
    )
    .unwrap();
    let bounded = mathema::convert_with_config_and_control_and_limits(
        r"\color{red}{x}",
        Format::LaTeX,
        Format::Omml,
        &config,
        &control,
        &OutputLimits::with_max_bytes(100_000),
    )
    .unwrap();
    assert_eq!(bounded.0, legacy.0);
    assert_eq!(
        bounded.1.iter().map(|d| &d.message).collect::<Vec<_>>(),
        legacy.1.iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}

#[test]
fn discarded_omml_diagnostics_do_not_consume_the_final_byte_budget() {
    let config = Config::default();
    let control = RequestControl::with_max_work(100_000);
    let input = r"\tiny x";
    let legacy =
        mathema::convert_with_config_and_diagnostics(input, Format::LaTeX, Format::Omml, &config)
            .unwrap();
    let bounded = mathema::convert_with_config_and_control_and_limits(
        input,
        Format::LaTeX,
        Format::Omml,
        &config,
        &control,
        &OutputLimits::with_max_bytes(legacy.0.len()),
    )
    .unwrap();
    assert_eq!(bounded.0, legacy.0);
    assert_eq!(
        bounded.1.iter().map(|d| &d.message).collect::<Vec<_>>(),
        legacy.1.iter().map(|d| &d.message).collect::<Vec<_>>(),
    );
}

#[test]
fn discarded_unicode_math_diagnostics_do_not_consume_the_final_byte_budget() {
    let config = Config::default();
    let control = RequestControl::with_max_work(100_000);
    let input = r"\tiny x";
    let legacy = mathema::convert_with_config_and_diagnostics(
        input,
        Format::LaTeX,
        Format::UnicodeMath,
        &config,
    )
    .unwrap();
    let bounded = mathema::convert_with_config_and_control_and_limits(
        input,
        Format::LaTeX,
        Format::UnicodeMath,
        &config,
        &control,
        &OutputLimits::with_max_bytes(legacy.0.len()),
    )
    .unwrap();
    assert_eq!(bounded.0, legacy.0);
    assert_eq!(
        bounded.1.iter().map(|d| &d.message).collect::<Vec<_>>(),
        legacy.1.iter().map(|d| &d.message).collect::<Vec<_>>(),
    );
}

#[test]
fn bounded_latex_preserves_pre_normalization_diagnostics_at_exact_budget() {
    let config = Config::default();
    let control = RequestControl::with_max_work(100_000);
    let input = r"\color{red}{x}";
    let legacy =
        mathema::convert_with_config_and_diagnostics(input, Format::LaTeX, Format::LaTeX, &config)
            .unwrap();
    let bounded = mathema::convert_with_config_and_control_and_limits(
        input,
        Format::LaTeX,
        Format::LaTeX,
        &config,
        &control,
        &OutputLimits::with_max_bytes(legacy.0.len()),
    )
    .unwrap();
    assert_eq!(bounded.0, legacy.0);
    assert_eq!(
        bounded.1.iter().map(|d| &d.message).collect::<Vec<_>>(),
        legacy.1.iter().map(|d| &d.message).collect::<Vec<_>>(),
    );
}

#[test]
fn bounded_latex_keeps_dropped_text_diagnostics_before_normalization() {
    let config = Config::default();
    let control = RequestControl::with_max_work(100_000);
    let input = format!(r"\color{{red}}{{\text{{{}}}}}", '\u{13}');
    let legacy =
        mathema::convert_with_config_and_diagnostics(&input, Format::LaTeX, Format::LaTeX, &config)
            .unwrap();
    let bounded = mathema::convert_with_config_and_control_and_limits(
        &input,
        Format::LaTeX,
        Format::LaTeX,
        &config,
        &control,
        &OutputLimits::with_max_bytes(legacy.0.len()),
    )
    .unwrap();
    assert!(
        !legacy.1.is_empty(),
        "the actual writer must report the control character"
    );
    assert_eq!(bounded.0, legacy.0);
    assert_eq!(
        bounded.1.iter().map(|d| &d.message).collect::<Vec<_>>(),
        legacy.1.iter().map(|d| &d.message).collect::<Vec<_>>(),
    );
}

#[test]
fn every_latex_script_budget_short_circuits_without_panicking() {
    use mathema::writer::Writer;
    use mathema::writer::latex::LatexWriter;

    for input in ["x_i^2", "x^2+y^2=z^2", "x^{a_b}", "x_{a^b}^{c_d}"] {
        let parsed = from_latex(input).unwrap();
        let expected =
            LatexWriter::write_compact(parsed.compact_expr(), &Config::default()).unwrap();
        let unlimited = LatexWriter::write_compact_with_limits(
            parsed.compact_expr(),
            &Config::default(),
            &OutputLimits::unlimited(),
        )
        .unwrap();
        assert_eq!(unlimited, expected, "unlimited output differs for {input}");
        let exact = LatexWriter::write_compact_with_limits(
            parsed.compact_expr(),
            &Config::default(),
            &OutputLimits::with_max_bytes(expected.len()),
        )
        .unwrap();
        assert_eq!(exact, expected, "exact output differs for {input}");
        for cap in 0..=expected.len() {
            let result = catch_unwind(AssertUnwindSafe(|| {
                LatexWriter::write_compact_with_limits(
                    parsed.compact_expr(),
                    &Config::default(),
                    &OutputLimits::with_max_bytes(cap),
                )
            }));
            let result = result.unwrap_or_else(|_| panic!("writer panicked for {input} at {cap}"));
            match result {
                Ok(output) => {
                    assert!(output.len() <= cap);
                    assert_eq!(output, expected, "{input} at {cap}");
                },
                Err(Error::OutputLimit { limit, .. }) => assert_eq!(limit, cap),
                Err(error) => panic!("unexpected {error:?} for {input} at {cap}"),
            }
        }
    }
}

#[test]
fn nested_scopes_restore_the_outer_control() {
    let outer = RequestControl::with_max_work(100);
    let inner = RequestControl::with_max_work(0);
    let result = outer.scope(|| {
        assert!(matches!(
            inner.scope(|| convert_with_control(
                "x",
                Format::LaTeX,
                Format::MathML,
                &Config::default(),
                &inner,
            )),
            Err(Error::LimitExceeded {
                kind: mathema::LimitKind::Work,
                ..
            })
        ));
        convert_with_control(
            "x",
            Format::LaTeX,
            Format::MathML,
            &Config::default(),
            &outer,
        )
    });
    assert!(result.is_ok());
}

#[test]
fn controls_are_independent_across_threads_and_panic_scopes_restore_tls() {
    let blocked = RequestControl::with_max_work(0);
    let allowed = RequestControl::with_max_work(100);
    let blocked_thread = thread::spawn(move || {
        convert_with_control(
            "x",
            Format::LaTeX,
            Format::MathML,
            &Config::default(),
            &blocked,
        )
    });
    let allowed_thread = thread::spawn(move || {
        convert_with_control(
            "x",
            Format::LaTeX,
            Format::MathML,
            &Config::default(),
            &allowed,
        )
    });
    assert!(matches!(
        blocked_thread.join().unwrap(),
        Err(Error::LimitExceeded {
            kind: mathema::LimitKind::Work,
            ..
        })
    ));
    assert!(allowed_thread.join().unwrap().is_ok());

    let panicking = RequestControl::with_max_work(0);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let _: Result<(), Error> = panicking.scope(|| panic!("scope test"));
    }));
    assert!(result.is_err());
    assert!(mathema::from_latex("x").is_ok());
}

#[test]
fn capped_diagnostics_match_unbounded_recovery_and_surviving_target_losses() {
    let config = Config::default();
    let source = r"\color{red}{\unknown{x}}";
    for target in [Format::UnicodeMath, Format::Omml, Format::LaTeX] {
        let (expected, diagnostics) =
            mathema::convert_with_config_and_diagnostics(source, Format::LaTeX, target, &config)
                .unwrap();
        let (actual, bounded) = mathema::convert_with_config_and_control_and_limits(
            source,
            Format::LaTeX,
            target,
            &config,
            &RequestControl::new(),
            &OutputLimits::with_max_bytes(expected.len()),
        )
        .unwrap();
        assert_eq!(expected, actual);
        assert!(!diagnostics.is_empty());
        let messages = |entries: Vec<mathema::Diagnostic>| {
            entries
                .into_iter()
                .map(|entry| (entry.kind, entry.message, entry.span))
                .collect::<Vec<_>>()
        };
        assert_eq!(messages(diagnostics), messages(bounded), "{target}");
    }
}

#[cfg(feature = "render")]
#[test]
fn bounded_svg_preserves_missing_glyph_and_host_paint_diagnostics() {
    let source = r#"<math><mstyle mathcolor="var(--ink)"><mtext>中</mtext></mstyle></math>"#;
    let (expected, diagnostics) =
        mathema::convert_with_diagnostics(source, Format::MathML, Format::Svg).unwrap();
    let (output, bounded) = mathema::convert_with_config_and_control_and_limits(
        source,
        Format::MathML,
        Format::Svg,
        &Config::default(),
        &RequestControl::new(),
        &OutputLimits::with_max_bytes(expected.len()),
    )
    .unwrap();
    assert_eq!(output, expected);
    assert_eq!(diagnostics.len(), 2);
    assert!(
        diagnostics
            .iter()
            .zip(&bounded)
            .all(|(a, b)| a.kind == b.kind && a.message == b.message)
    );
    assert_eq!(diagnostics.len(), bounded.len());
}

#[test]
fn clones_share_work_and_cancellation_while_forks_start_fresh() {
    let control = RequestControl::with_max_work(3);
    let worker = control.clone();
    thread::spawn(move || worker.checkpoint(2))
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(control.work(), 2);
    assert!(control.checkpoint(2).is_err());
    let independent = control.fork();
    control.cancel();
    assert!(control.clone().is_cancelled());
    assert!(!independent.is_cancelled());
    assert!(!control.fork().is_cancelled());
    assert_eq!(independent.work(), 0);
    independent.checkpoint(3).unwrap();
    assert!(matches!(
        independent.checkpoint(1),
        Err(Error::LimitExceeded {
            kind: mathema::LimitKind::Work,
            limit: 3,
            ..
        })
    ));
    assert_eq!(control.work(), 2);
}

#[test]
fn concurrent_charges_share_one_work_limit() {
    let control = RequestControl::with_max_work(101);
    let start = std::sync::Barrier::new(4);
    let successes = thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    let mut successes = 0;
                    loop {
                        match control.checkpoint(3) {
                            Ok(()) => successes += 1,
                            Err(Error::LimitExceeded {
                                kind: mathema::LimitKind::Work,
                                limit: 101,
                                ..
                            }) => return successes,
                            Err(error) => panic!("unexpected checkpoint error: {error}"),
                        }
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .sum::<usize>()
    });
    assert_eq!(successes, 33);
    assert_eq!(control.work(), 99);
    control.checkpoint(2).unwrap();
    assert_eq!(control.work(), 101);
}

#[test]
fn shared_work_counter_refuses_overflow_at_the_maximum_budget() {
    let control = RequestControl::with_max_work(usize::MAX);
    control.checkpoint(usize::MAX).unwrap();
    assert!(matches!(
        control.checkpoint(1),
        Err(Error::LimitExceeded {
            kind: mathema::LimitKind::Work,
            ..
        })
    ));
    assert_eq!(control.work(), usize::MAX);
}

#[test]
fn profiled_latex_reports_literal_unicode_even_after_color_normalization() {
    let config = Config::default().with_latex_profile(mathema::LatexProfile::PdfLaTeX);
    let source = r"\textcolor{red}{🙂}";
    let regular =
        mathema::convert_with_config_and_diagnostics(source, Format::LaTeX, Format::LaTeX, &config)
            .unwrap();
    let bounded = mathema::convert_with_config_and_control_and_limits(
        source,
        Format::LaTeX,
        Format::LaTeX,
        &config,
        &RequestControl::new(),
        &OutputLimits::with_max_bytes(regular.0.len()),
    )
    .unwrap();
    assert_eq!(bounded.0, regular.0);
    let messages =
        |list: Vec<mathema::Diagnostic>| list.into_iter().map(|r| r.message).collect::<Vec<_>>();
    assert!(
        !regular.1.is_empty(),
        "literal Unicode needs a portable-profile diagnostic"
    );
    assert_eq!(messages(bounded.1), messages(regular.1));
}

#[cfg(feature = "render")]
#[test]
fn composing_svg_limits_keeps_each_cancellation_source() {
    use std::sync::atomic::Ordering;
    let parsed = mathema::from_latex("x").unwrap();
    for cancel in 0..4 {
        let first = Arc::new(AtomicBool::new(false));
        let second = Arc::new(AtomicBool::new(false));
        let output_request = RequestControl::new();
        let svg_request = RequestControl::new();
        let output = OutputLimits::unlimited()
            .with_cancellation(first.clone())
            .with_request_control(&output_request);
        let limits = mathema::SvgLimits::default()
            .with_cancellation(second.clone())
            .with_output_limits(&output)
            .with_request_control(&svg_request);
        match cancel {
            0 => first.store(true, Ordering::Release),
            1 => second.store(true, Ordering::Release),
            2 => output_request.cancel(),
            _ => svg_request.cancel(),
        }
        assert!(
            matches!(
                parsed.to_svg_with_svg_options_and_limits(&mathema::SvgOptions::default(), &limits),
                Err(Error::RequestCancelled)
            ),
            "cancellation source {cancel}"
        );
    }
}

#[cfg(feature = "render")]
#[test]
fn controlled_svg_conversion_keeps_an_output_limit_request_control() {
    let output_request = RequestControl::new();
    let conversion_request = RequestControl::new();
    let limits = OutputLimits::unlimited().with_request_control(&output_request);
    output_request.cancel();

    let error = convert_with_control_and_limits(
        "x",
        Format::LaTeX,
        Format::Svg,
        &Config::default(),
        &conversion_request,
        &limits,
    )
    .expect_err("the output request cancellation must survive conversion composition");
    assert!(matches!(error, Error::RequestCancelled));
}

#[cfg(feature = "render")]
#[test]
fn controlled_svg_charges_layout_work_for_direct_and_prepared_outputs() {
    let parsed = mathema::from_latex("x + y").unwrap();
    let control = RequestControl::with_max_work(0);
    let direct = control.scope(|| parsed.to_svg());
    assert!(matches!(
        direct,
        Err(Error::LimitExceeded {
            kind: mathema::LimitKind::Work,
            limit: 0,
            ..
        })
    ));

    let prepared = parsed
        .prepare_render(&mathema::RenderOptions::default())
        .unwrap();
    let control = RequestControl::with_max_work(0);
    let geometry = control.scope(|| prepared.geometry(&mathema::RenderOptions::default()));
    assert!(
        geometry.is_ok(),
        "geometry should not scan the layout under control"
    );

    let control = RequestControl::with_max_work(0);
    let prepared_result =
        control.scope(|| prepared.to_svg_text(&mathema::RenderOptions::default()));
    assert!(matches!(
        prepared_result,
        Err(Error::LimitExceeded {
            kind: mathema::LimitKind::Work,
            limit: 0,
            ..
        })
    ));
}

#[cfg(feature = "render")]
#[test]
fn bounded_svg_limits_cover_flat_and_nested_prepared_equations() {
    use std::sync::atomic::Ordering;

    for input in ["x + y + z", r#"\frac{a+b}{\sqrt{c^2+d^2}}"#] {
        let parsed = mathema::from_latex(input).unwrap();
        let error = parsed
            .to_svg_with_svg_options_and_limits(
                &mathema::SvgOptions::default(),
                &mathema::SvgLimits::with_max_bytes(1),
            )
            .unwrap_err();
        assert!(matches!(error, Error::OutputLimit { limit: 1, .. }));

        let cancelled = Arc::new(AtomicBool::new(true));
        let limits = mathema::SvgLimits::default().with_cancellation(cancelled.clone());
        let error = parsed
            .to_svg_with_svg_options_and_limits(&mathema::SvgOptions::default(), &limits)
            .unwrap_err();
        assert!(matches!(error, Error::RequestCancelled));
        cancelled.store(false, Ordering::Release);
    }
}

#[cfg(feature = "render")]
#[test]
fn controlled_one_shot_svg_completes_with_a_generous_budget() {
    let control = RequestControl::with_max_work(100_000);
    let output = convert_with_control_and_limits(
        r#"\frac{a+b}{\sqrt{c^2+d^2}}"#,
        Format::LaTeX,
        Format::Svg,
        &Config::default(),
        &control,
        &OutputLimits::unlimited(),
    )
    .unwrap();
    assert!(output.starts_with("<svg "));
    assert!(control.work() > 0);
}

#[test]
fn mtef_decoder_reservations_follow_available_input_and_request_limits() {
    fn check_allocations(read: impl FnOnce() -> mathema::Result<mathema::ConvertResult>) {
        thread_local! { static BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
        BYTES.set(0);
        let result = allocations::observe(|_, size| BYTES.set(BYTES.get() + size), read);
        assert!(matches!(result, Err(Error::MtefParse { .. })));
        // Include every allocation and reallocation, including the decoder's
        // fixed font table and the error message.
        assert!(
            BYTES.get() < 8 * 1024,
            "decoder requested {} bytes",
            BYTES.get()
        );
    }

    let config = Config::default();
    // A 28-byte Equation Native header claiming almost 4 GiB of payload.
    let mut header = [0; 28];
    header[0] = 28;
    header[2..6].copy_from_slice(&0x0002_0000u32.to_le_bytes());
    header[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    check_allocations(|| mathema::from_mtef_bytes_with(&header, &config));

    // A 255 × 255 matrix truncated immediately after the declared dimensions.
    let matrix = [5, 1, 1, 5, 0, 0, 0, 5, 0, 0, 0, 0, 255, 255];
    check_allocations(|| mathema::from_mtef_bytes_with(&matrix, &config));

    // A small declared payload can be followed by unused container storage.
    let mut padded = vec![0; 65_536];
    padded[..28].copy_from_slice(&header);
    padded[8..12].copy_from_slice(&(matrix.len() as u32).to_le_bytes());
    padded[28..28 + matrix.len()].copy_from_slice(&matrix);
    check_allocations(|| mathema::from_mtef_bytes_with(&padded, &config));

    // Even a large wire buffer gets a small reservation with one node or one
    // work unit left. The first record after the valid header is unknown.
    let mut input = vec![0; 65_536];
    input[..8].copy_from_slice(&[5, 1, 1, 5, 0, 0, 0, 98]);
    check_allocations(|| mathema::from_mtef_bytes_with(&input, &config.with_max_nodes(Some(1))));
    let control = RequestControl::with_max_work(65_536);
    control.checkpoint(65_535).unwrap();
    check_allocations(|| mathema::from_mtef_bytes_with_control(&input, &config, &control));
}

/// A thread-local destructor that runs a controlled OMML read must still find
/// the request control alive. The control's storage is first touched by the
/// uncontrolled read, so it is destroyed after the hook registered later.
#[test]
fn controlled_omml_read_works_in_a_later_thread_local_destructor() {
    use mathema::reader::{Reader, omml::OmmlReader};
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU8, Ordering};

    fn read() -> mathema::Result<()> {
        OmmlReader::parse_compact("<m:oMath/>", &Config::default()).map(drop)
    }
    static OUTCOME: AtomicU8 = AtomicU8::new(0);
    struct AtExit(Cell<bool>);
    impl Drop for AtExit {
        fn drop(&mut self) {
            if self.0.get() {
                let done = catch_unwind(|| RequestControl::with_max_work(16).scope(read));
                let outcome = match done {
                    Ok(Ok(())) => 1,
                    Ok(Err(_)) => 3,
                    Err(_) => 2,
                };
                OUTCOME.store(outcome, Ordering::SeqCst);
            }
        }
    }
    thread_local! {
        static HOOK: AtExit = const { AtExit(Cell::new(false)) };
    }
    thread::spawn(|| {
        read().unwrap();
        HOOK.with(|hook| hook.0.set(true));
        RequestControl::new().scope(read).unwrap();
    })
    .join()
    .unwrap();
    assert_eq!(OUTCOME.load(Ordering::SeqCst), 1);
}

/// The LaTeX writer reads a deeply nested output back to check its depth.
/// That read is not the caller's work: the work a conversion charges grows by
/// the same amount for each level of nesting, below the depth at which the
/// writer reads its output back and past it, so a budget that fits the
/// conversion without the read still fits.
#[test]
fn latex_read_back_charges_no_work() {
    let work = |depth: usize| {
        let input = format!("{}x{}", r"\sqrt{".repeat(depth), "}".repeat(depth));
        let control = RequestControl::new();
        convert_with_control(
            &input,
            Format::LaTeX,
            Format::LaTeX,
            &Config::default(),
            &control,
        )
        .unwrap();
        control.work()
    };
    let works: Vec<usize> = (8..=40).map(work).collect();
    let steps: Vec<usize> = works.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(steps.iter().all(|&step| step == steps[0]), "{works:?}");
    // Past the read-back depth too, and up to the reader's depth limit.
    assert_eq!(work(120) - work(40), 80 * steps[0]);
}

#[cfg(feature = "raster")]
#[track_caller]
fn check_raster_work(
    label: &str,
    work: usize,
    expected: &[u8],
    render: impl Fn() -> mathema::Result<Vec<u8>>,
) {
    let exact = RequestControl::with_max_work(work);
    let image = exact
        .scope(&render)
        .unwrap_or_else(|e| panic!("{label} at {work}: {e}"));
    assert!(image == expected, "{label}: image differs at {work}");
    assert_eq!(exact.work(), work, "{label}");
    let short = RequestControl::with_max_work(work - 1);
    let result = short.scope(render);
    assert!(
        matches!(
            result,
            Err(Error::LimitExceeded { kind: mathema::LimitKind::Work, limit, .. }) if limit == work - 1
        ),
        "{label} at {}: {:?}",
        work - 1,
        result.map(|bytes| bytes.len())
    );
}

#[cfg(feature = "raster")]
#[test]
fn raster_work_boundaries_match_each_prepared_route() {
    use mathema::render::raster::*;
    use mathema::{prepare_render, prepare_render_compact};

    const FORMULAS: &[&str] = &[
        r"x",
        r"\sqrt[3]{\frac{a+b}{c-d}}",
        r"\sum_{i=0}^{n} \int_0^1 f_i(x)\,dx",
        r"\begin{pmatrix} a & b & c \\ d & e & f \\ g & h & i \end{pmatrix}",
        r"\left( \frac{\partial^2 u}{\partial x^2} \right)",
        r"\text{hello world, a long text run of many characters}",
        r"\overbrace{a+b+c}^{3} \underbrace{x+y}_{2}",
        r"\color{red}{x} + \colorbox{yellow}{$y$}",
        r"\widehat{abc} \widetilde{xyz} \overrightarrow{AB}",
        r"\begin{cases} x & x>0 \\ -x & \text{otherwise} \end{cases}",
        r"\ce{H2O + CO2 -> H2CO3}",
        r"\xymatrix{A \ar[r] & B \ar[d] \\ C & D}",
        r"^2 x",
        r"\foo{a}{b} + \unknownsymbol",
        r"🙂 + ⨌ + 𝔸",
    ];

    // Each entry point prepares its own representation. In particular, the
    // parsed result attaches leading scripts, while the raw trees keep them.
    #[track_caller]
    fn check(
        label: &str,
        prepared: impl FnOnce() -> mathema::Result<Vec<u8>>,
        direct: impl Fn() -> mathema::Result<Vec<u8>>,
        diagnostics: impl Fn() -> mathema::Result<Vec<u8>>,
    ) -> Vec<u8> {
        let measure = RequestControl::new();
        let expected = measure
            .scope(prepared)
            .unwrap_or_else(|e| panic!("{label}: {e}"));
        check_raster_work(label, measure.work(), &expected, direct);
        check_raster_work(label, measure.work(), &expected, diagnostics);
        expected
    }

    let limits = RasterRequestLimits::default();
    for (i, &latex) in FORMULAS.iter().enumerate() {
        let parsed = from_latex(latex).unwrap();
        let heap = parsed.expr();
        let compact = parsed.compact_expr();
        // Pay the one-time normalization cost of ^2 x before measuring reuse.
        parsed.to_png().unwrap();
        for format in [ImageFormat::Png, ImageFormat::Jpeg] {
            for display in [None, Some(true)] {
                let mut options = RasterOptions::default()
                    .with_format(format)
                    .with_background((i % 2 == 1).then_some([255; 4]));
                options.render.display_mode = display;
                let label = format!("{latex} {format:?} {display:?}");

                check(
                    &format!("parsed {label}"),
                    || parsed.prepare_render(&options.render)?.to_image(&options),
                    || parsed.to_image_with_request_limits(&options, &limits),
                    || {
                        parsed
                            .to_image_with_diagnostics_and_request_limits(&options, &limits)
                            .map(|v| v.0)
                    },
                );
                check(
                    &format!("compact {label}"),
                    || prepare_render_compact(compact, &options.render)?.to_image(&options),
                    || render_to_image_compact(compact, &options),
                    || render_to_image_compact_with_diagnostics(compact, &options).map(|v| v.0),
                );
                let expected = check(
                    &format!("heap {label}"),
                    || prepare_render(&heap, &options.render)?.to_image(&options),
                    || render_to_image(&heap, &options),
                    || {
                        render_to_image_with_diagnostics_and_request_limits(
                            &heap, &options, &limits,
                        )
                        .map(|v| v.0)
                    },
                );
                // Outside the scope an unattributed heap tree uses its own layout and painter.
                assert!(
                    render_to_image(&heap, &options).unwrap() == expected,
                    "{label}"
                );
            }
        }
    }
}

#[cfg(feature = "raster")]
#[test]
fn cancelled_scope_stops_direct_and_prepared_raster_routes() {
    use mathema::render::raster::*;

    let options = RasterOptions::default();
    let parsed = from_latex(r"\frac{a}{b}").unwrap();
    let heap = parsed.expr();
    let prepared = parsed.prepare_render(&options.render).unwrap();
    let cancelled = RequestControl::new();
    cancelled.cancel();
    for result in [
        cancelled.scope(|| render_to_image(&heap, &options)),
        cancelled.scope(|| render_to_image_compact(parsed.compact_expr(), &options)),
        cancelled.scope(|| parsed.to_png()),
        cancelled.scope(|| prepared.to_image(&options)),
        cancelled.scope(|| prepared.to_image_with_diagnostics(&options).map(|v| v.0)),
    ] {
        assert!(matches!(result, Err(Error::RequestCancelled)), "{result:?}");
    }
}

#[cfg(feature = "raster")]
#[test]
fn raster_routes_share_prepared_work_budget() {
    use mathema::render::raster::*;
    use mathema::{prepare_render, prepare_render_compact};

    #[track_caller]
    fn check(work: usize, expected: &[u8], render: impl Fn() -> mathema::Result<Vec<u8>>) {
        check_raster_work("shared prepared budget", work, expected, render);
    }

    let parsed = from_latex(r"\frac{x^2+1}{y}").unwrap();
    let heap = parsed.expr();
    let compact = parsed.compact_expr();
    let limits = RasterRequestLimits::default();
    let pixels = limits.pixels();
    for format in [ImageFormat::Png, ImageFormat::Jpeg] {
        let options = RasterOptions::default().with_format(format);
        let prepare = || prepare_render_compact(compact, &options.render);
        let measure = RequestControl::new();
        let prepared = measure.scope(prepare).unwrap();
        let preparation = measure.work();
        let expected = measure.scope(|| prepared.to_image(&options)).unwrap();
        let work = measure.work();
        // A retained layout only pays the output portion on each reuse.
        check(work - preparation, &expected, || {
            prepared.to_image(&options)
        });
        check(work - preparation, &expected, || {
            prepared.to_image_with_diagnostics(&options).map(|v| v.0)
        });
        check(work, &expected, || prepare()?.to_image(&options));
        check(work, &expected, || {
            parsed
                .prepare_render(&options.render)?
                .to_image_with_diagnostics(&options)
                .map(|v| v.0)
        });
        check(work, &expected, || {
            render_to_image_compact(compact, &options)
        });
        check(work, &expected, || {
            render_to_image_compact_with_diagnostics_and_limits(compact, &options, &pixels)
                .map(|v| v.0)
        });
        check(work, &expected, || {
            parsed.to_image_with_request_limits(&options, &limits)
        });
        check(work, &expected, || {
            parsed
                .to_image_with_diagnostics_and_request_limits(&options, &limits)
                .map(|v| v.0)
        });
        match format {
            ImageFormat::Png => {
                check(work, &expected, || parsed.to_png());
                check(work, &expected, || {
                    parsed.to_png_with_diagnostics().map(|v| v.0)
                });
            },
            _ => {
                check(work, &expected, || parsed.to_jpeg());
                check(work, &expected, || {
                    parsed.to_jpeg_with_diagnostics().map(|v| v.0)
                });
            },
        }

        // Heap preparation also validates the heap tree before compaction.
        let prepare = || prepare_render(&heap, &options.render);
        let measure = RequestControl::new();
        assert_eq!(
            measure.scope(|| prepare()?.to_image(&options)).unwrap(),
            expected
        );
        let work = measure.work();
        check(work, &expected, || {
            prepare()?.to_image_with_limits(&options, &pixels)
        });
        check(work, &expected, || {
            prepare()?
                .to_image_with_diagnostics_and_request_limits(&options, &limits)
                .map(|v| v.0)
        });
        check(work, &expected, || render_to_image(&heap, &options));
        check(work, &expected, || {
            render_to_image_with_diagnostics(&heap, &options).map(|v| v.0)
        });
    }
}

#[cfg(feature = "raster")]
#[test]
fn raster_cancellation_precedes_layout_and_diagnostics() {
    use mathema::{
        RasterOptions, RasterRequestLimits, render_to_image_with_diagnostics_and_request_limits,
    };

    let options = RasterOptions::default();
    let parsed = from_latex("x+y").unwrap();
    let heap = parsed.expr();
    let prepared = parsed.prepare_render(&options.render).unwrap();
    let cancelled = RequestControl::new();
    let limits = RasterRequestLimits::default().with_request_control(&cancelled);
    cancelled.cancel();
    // A separate zero budget exposes any attempt to charge validation or
    // output before checking the cancellation flag attached to the limits.
    let budget = RequestControl::with_max_work(0);
    for result in [
        budget.scope(|| {
            render_to_image_with_diagnostics_and_request_limits(&heap, &options, &limits)
        }),
        budget.scope(|| parsed.to_image_with_diagnostics_and_request_limits(&options, &limits)),
        budget.scope(|| prepared.to_image_with_diagnostics_and_request_limits(&options, &limits)),
    ] {
        assert!(matches!(result, Err(Error::RequestCancelled)));
    }
}
