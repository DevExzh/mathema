//! MathML `<mo>` of several operator glyphs that no package names as one
//! symbol (`≈≈`, `::=`, `−−`), the zero spacing that makes an `<mo>`
//! ordinary, and a script on nothing after a large operator: every route
//! writes them so that they read back as themselves.

use mathema::ast::normalize::normalize_compact_expr;
use mathema::ast::{MathNode, SymbolKind};
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::reader::mathml::MathmlReader;
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;
use mathema::writer::mathml::MathmlWriter;
use mathema::{Config, Format, convert, from_latex, from_mathml};

fn math(body: &str) -> String {
    format!("<math><mi>a</mi>{body}<mi>b</mi></math>")
}

/// LaTeX of MathML through the compact reader, normalization and writer.
fn compact_latex(mathml: &str) -> String {
    let config = Config::default();
    let mut read = MathmlReader::parse_compact(mathml, &config).unwrap();
    normalize_compact_expr(&mut read.expr).unwrap();
    LatexWriter::write_compact(&read.expr, &config).unwrap()
}

/// LaTeX read and written again through the compact route.
fn compact_latex_again(latex: &str) -> String {
    let config = Config::default();
    let mut read = LatexReader::parse_compact(latex, &config).unwrap();
    normalize_compact_expr(&mut read.expr).unwrap();
    LatexWriter::write_compact(&read.expr, &config).unwrap()
}

/// MathML of LaTeX through the compact route.
fn compact_mathml(latex: &str) -> String {
    let config = Config::default();
    let mut read = LatexReader::parse_compact(latex, &config).unwrap();
    normalize_compact_expr(&mut read.expr).unwrap();
    MathmlWriter::write_compact(&read.expr, &config).unwrap()
}

/// MathML → LaTeX → MathML and LaTeX → MathML → LaTeX give back what they
/// started from, on every route.
fn assert_stable(mathml: &str, latex: &str) {
    assert_eq!(compact_latex(mathml), latex, "{mathml}");
    assert_eq!(
        convert(mathml, Format::MathML, Format::LaTeX).unwrap(),
        latex,
        "{mathml}"
    );
    assert_eq!(
        from_mathml(mathml).unwrap().to_latex().unwrap(),
        latex,
        "{mathml}"
    );
    assert_eq!(compact_latex_again(latex), latex, "{latex}");
    let written = convert(mathml, Format::MathML, Format::MathML).unwrap();
    let through_latex = convert(latex, Format::LaTeX, Format::MathML).unwrap();
    assert_eq!(through_latex, written, "{mathml} via {latex}");
    assert_eq!(compact_mathml(latex), written, "{latex}");
    let back = convert(&through_latex, Format::MathML, Format::LaTeX).unwrap();
    assert_eq!(back, latex, "{latex} via {through_latex}");
}

#[test]
fn glyph_runs_are_one_operator_of_their_commands() {
    for (mo, latex) in [
        ("≈≈", r"a\mathrel{\approx\approx} b"),
        ("::=", r"a\mathrel{::=} b"),
        ("−−", r"a\mathbin{--} b"),
        // mathtools' `\vcentcolon`, a relation: the list does not have `∶`,
        // so the run has the class `<mo>∶</mo>` has, as TeX sets
        // `\vcentcolon\approx\approx`.
        ("∶≈≈", r"a\mathrel{\vcentcolon\approx\approx} b"),
        ("∶∶", r"a\mathrel{\vcentcolon\vcentcolon} b"),
        ("≠≠", r"a\mathrel{\neq\neq} b"),
        // TeX would space the relation from the binary operator made
        // ordinary after it: each glyph is braced, an ordinary atom.
        ("=+", r"a\mathrel{{=}{+}} b"),
        // `⇈` has no canonical command, only `\upuparrows`; MathML's
        // dictionary does not list it, so the run is ordinary.
        ("⇈⇈", r"a\mathord{\upuparrows\upuparrows}b"),
    ] {
        assert_stable(&math(&format!("<mo>{mo}</mo>")), latex);
    }
    // A glyph only a command of one class spells keeps that command in a run
    // the reader made of it (fuzz_latex_roundtrip found `{⇈}` written raw).
    for latex in [
        r"\mathord{\upuparrows < < <}",
        r"a\mathrel{\upuparrows\upuparrows}b",
        // A color the writer cannot write leaves its glyphs an ordinary
        // atom, written as the run the reader makes of it.
        r"A\color{_}<<",
        r"A\color{__}$\upuparrows<<<",
    ] {
        let once = convert(latex, Format::LaTeX, Format::LaTeX).unwrap();
        assert!(once.is_ascii(), "{latex} -> {once}");
        assert_eq!(
            convert(&once, Format::LaTeX, Format::LaTeX).unwrap(),
            once,
            "{latex}"
        );
        assert_eq!(compact_latex_again(&once), once, "{latex}");
    }
}

#[test]
fn a_glyph_run_reads_as_one_symbol_of_its_class() {
    for (latex, kind, text) in [
        (r"\mathrel{\approx\approx}", SymbolKind::Relation, "≈≈"),
        (r"\mathrel{::=}", SymbolKind::Relation, "::="),
        (r"\mathbin{--}", SymbolKind::BinaryOp, "−−"),
        (r"\mathord{\approx\approx}", SymbolKind::Ordinary, "≈≈"),
        (r"\mathrel{{=}{+}}", SymbolKind::Relation, "=+"),
    ] {
        assert_eq!(
            from_latex(latex).unwrap().expr().nodes,
            vec![MathNode::Symbol(kind, text.into())],
            "{latex}"
        );
    }
    // Glyphs TeX spaces apart stay apart; a mathtools relation stays the
    // glyphs it is set closer than.
    for latex in [
        r"\mathrel{=+}",
        r"\mathpunct{,,}",
        r"\mathrel{\vcentcolon\approx}",
        r"\mathrel{(=}",
    ] {
        assert!(
            !matches!(
                from_latex(latex).unwrap().expr().nodes.as_slice(),
                [MathNode::Symbol(..)]
            ),
            "{latex}"
        );
    }
}

#[test]
fn glyph_runs_keep_their_class_and_scripts() {
    for (mathml, latex) in [
        (
            r#"<mo data-mjx-texclass="ORD">≈≈</mo>"#,
            r"a\mathord{\approx\approx}b",
        ),
        (
            r#"<mo data-mjx-texclass="BIN">≈≈</mo>"#,
            r"a\mathbin{\approx\approx} b",
        ),
        (
            r#"<mo data-mjx-texclass="REL">∶≈≈</mo>"#,
            r"a\mathrel{\vcentcolon\approx\approx} b",
        ),
        (
            "<msup><mo>≈≈</mo><mn>2</mn></msup>",
            r"a\mathrel{\approx\approx}^{2}b",
        ),
        ("<msub><mo>::=</mo><mi>i</mi></msub>", r"a\mathrel{::=}_ib"),
    ] {
        assert_stable(&math(mathml), latex);
    }
}

#[test]
fn zero_spacing_makes_any_operator_string_ordinary() {
    // Whichever glyph comes first: `≈`, `=` and `−` are listed, `∶` is not.
    for (mo, command) in [
        ("≈∶", "approxcolon"),
        ("=∷", "Eqqcolon"),
        ("−∶", "eqcolon"),
        ("∶≈", "colonapprox"),
        ("∶−", "coloneq"),
    ] {
        let mathml = math(&format!(r#"<mo lspace="0" rspace="0">{mo}</mo>"#));
        assert_stable(&mathml, &format!(r"a\mathord{{\{command}}}b"));
    }
    for mo in ["≈≈", "::=", "∶≈≈"] {
        let mathml = math(&format!(r#"<mo lspace="0em" rspace="0em">{mo}</mo>"#));
        assert_eq!(
            from_mathml(&mathml).unwrap().expr().nodes[1],
            MathNode::Symbol(SymbolKind::Ordinary, mo.into()),
            "{mo}"
        );
    }
    // A lone listed glyph keeps its reading, and one zero space is no class.
    let equals = math(r#"<mo lspace="0" rspace="0">=</mo>"#);
    assert_eq!(
        from_mathml(&equals).unwrap().expr().nodes[1],
        MathNode::Symbol(SymbolKind::Relation, "=".into())
    );
    let one_side = math(r#"<mo lspace="0">≈∶</mo>"#);
    assert_eq!(compact_latex(&one_side), r"a\approxcolon b");
}

#[test]
fn a_script_on_nothing_after_a_large_operator_is_its_body() {
    // TeX reads `\sum{}_1` as the operator and an empty atom with the
    // script; MathML writes it as `<mo>∑</mo><msub><mrow/>…</msub>`.
    let mathml = "<math><mo>∑</mo><msub><mrow/><mn>1</mn></msub></math>";
    let latex = r"\sum {{}_{1}}";
    assert_eq!(compact_latex(mathml), latex);
    assert_eq!(
        convert(mathml, Format::MathML, Format::LaTeX).unwrap(),
        latex
    );
    for source in [r"\sum{{}_1}", r"\sum{}_1", latex] {
        assert_eq!(
            convert(source, Format::LaTeX, Format::LaTeX).unwrap(),
            latex,
            "{source}"
        );
        assert_eq!(compact_latex_again(source), latex, "{source}");
        let through = convert(source, Format::LaTeX, Format::MathML).unwrap();
        assert_eq!(
            convert(&through, Format::MathML, Format::LaTeX).unwrap(),
            latex,
            "{source} via {through}"
        );
    }
    // Followed by more scripts on nothing, and after a second operator,
    // which is the first one's body.
    for mathml in [
        "<math><mo>∑</mo><msub><mrow/><mn>1</mn></msub><msub><mrow/><mn>2</mn></msub></math>",
        "<math><mo>∑</mo><mo>∫</mo><msup><mrow/><mn>2</mn></msup></math>",
    ] {
        let latex = compact_latex(mathml);
        assert_eq!(compact_latex_again(&latex), latex, "{mathml}");
        let written = convert(mathml, Format::MathML, Format::MathML).unwrap();
        assert_eq!(
            convert(&latex, Format::LaTeX, Format::MathML).unwrap(),
            written,
            "{latex}"
        );
    }
}

/// LaTeX through MathML and back.
fn latex_via_mathml(latex: &str) -> String {
    let mathml = convert(latex, Format::LaTeX, Format::MathML).unwrap();
    convert(&mathml, Format::MathML, Format::LaTeX).unwrap()
}

#[test]
fn an_ordinary_run_of_tex_specials_is_no_operator_name() {
    // `#`, `_`, `&` and `\` are no letters: the run stays an ordinary atom
    // through MathML, not `\operatorname{\#\#}`.
    for (latex, written) in [
        (r"a\mathord{\#\#}b", r"a\mathord{\#\#}b"),
        (r"a\mathord{\partial\_}b", r"a\mathord{\partial\char`\_}b"),
        (r"a\mathord{\&\cap}b", r"a\mathord{\&\cap}b"),
        (
            r"\overset{x}{\mathord{\partial\_}}",
            r"\overset{x}{\mathord{\partial\char`\_}}",
        ),
    ] {
        assert_eq!(
            convert(latex, Format::LaTeX, Format::LaTeX).unwrap(),
            written
        );
        assert_eq!(latex_via_mathml(latex), written, "{latex}");
        assert_eq!(latex_via_mathml(written), written, "{written}");
    }
    assert_stable(&math("<mo>##</mo>"), r"a\mathord{\#\#}b");
}

#[test]
fn brackets_large_operators_and_selectors_make_no_run() {
    // A class marker on text with a bracket or large operator is not that
    // of a run, which LaTeX's class atoms could not spell glyph by glyph.
    for mo in ["∂⟨#", "∑/-#", "(=", "≈|"] {
        let mathml = math(&format!(r#"<mo data-mjx-texclass="BIN">{mo}</mo>"#));
        assert!(
            !matches!(
                from_mathml(&mathml).unwrap().expr().nodes[1],
                MathNode::Symbol(SymbolKind::BinaryOp, _)
            ),
            "{mo}"
        );
    }
    // `≨︀` (`&lvertneqq;`) is one glyph and its variation selector, not two
    // glyphs: the selector is no brace group of its own.
    let latex = convert(&math("<mo>&lvertneqq;</mo>"), Format::MathML, Format::LaTeX).unwrap();
    assert!(!latex.contains("{\u{FE00}}"), "{latex}");
}

#[cfg(feature = "render")]
#[test]
fn a_variation_selector_takes_no_room() {
    fn width(mathml: &str) -> f64 {
        let svg = from_mathml(mathml).unwrap().to_svg().unwrap();
        let start = svg.find("viewBox=\"").unwrap() + 9;
        let values: Vec<f64> = svg[start..]
            .split('"')
            .next()
            .unwrap()
            .split_whitespace()
            .map(|v| v.parse().unwrap())
            .collect();
        values[2]
    }
    for (selected, base) in [
        ("&lvertneqq;", "≨"),
        ("&vsubne;", "⊊"),
        ("&caps;", "∩"),
        ("&lesg;", "⋚"),
    ] {
        assert_eq!(
            width(&math(&format!("<mo>{selected}</mo>"))),
            // The base glyph ordinary, as the list does not have the pair.
            width(&math(&format!(r#"<mo lspace="0" rspace="0">{base}</mo>"#))),
            "{selected}"
        );
    }
    // A combining overlay is still drawn over its base.
    assert!(width(&math("<mo>&nvlt;</mo>")) > 0.0);
}

#[test]
fn binary_and_punctuation_runs_carry_only_their_class_in_mathml() {
    // MathJax spaces the class itself and would add an explicit `lspace` or
    // `rspace` to it, so the run carries its class alone, as MathJax writes
    // it.
    for (mo, marker) in [("−−", "BIN"), (",,", "PUNCT")] {
        let mathml = math(&format!("<mo>{mo}</mo>"));
        let written = convert(&mathml, Format::MathML, Format::MathML).unwrap();
        assert!(
            written.contains(&format!(r#"<mo data-mjx-texclass="{marker}">{mo}</mo>"#)),
            "{written}"
        );
        assert_eq!(
            convert(&written, Format::MathML, Format::MathML).unwrap(),
            written
        );
    }
}

#[test]
fn an_empty_atom_after_a_large_operator_is_written_once() {
    // `{}` after the operator is that atom and ends the operator's body:
    // no second `{}` is added on each trip through MathML.
    for latex in [r"\sum^x{}a", r"\sum\nolimits^x{}<", r"\sum_{1}{}{}a"] {
        let once = latex_via_mathml(latex);
        assert_eq!(latex_via_mathml(&once), once, "{latex}");
        assert_eq!(
            once.matches("{}").count(),
            latex.matches("{}").count(),
            "{latex} -> {once}"
        );
    }
    // A group of ordinary atoms markup drops the braces of is ended as the
    // atom it leads would be.
    let mathml = "<math><munder><mo>∑</mo><mi>a</mi></munder>\
                  <mrow><mi>a</mi><mo>\"</mo><mn>2</mn></mrow></math>";
    let once = convert(mathml, Format::MathML, Format::LaTeX).unwrap();
    let twice = latex_via_mathml(&once);
    assert_eq!(latex_via_mathml(&twice), twice, "{once}");
}

#[test]
fn ascii_operators_keep_their_class() {
    // `"` alone is ordinary and `-` a binary operator: another class is
    // written as its class atom, which reads back as that class.
    for (mathml, latex) in [
        (r#"<mo data-mjx-texclass="BIN">"</mo>"#, r#"a\mathbin{"}2"#),
        (r#"<mo data-mjx-texclass="REL">-</mo>"#, r"a\mathrel{-}2"),
    ] {
        let mathml = format!("<math><mi>a</mi>{mathml}<mn>2</mn></math>");
        let written = convert(&mathml, Format::MathML, Format::LaTeX).unwrap();
        assert_eq!(written.replace(' ', ""), latex.replace(' ', ""), "{mathml}");
        assert_eq!(latex_via_mathml(&written), written, "{written}");
        assert_eq!(compact_latex_again(&written), written, "{written}");
    }
}

#[test]
fn a_run_on_leading_scripts_is_written_as_its_run() {
    // MathML writes `\mathinner{==}` as a row of the glyphs, which becomes the
    // base of the leading script: its first LaTeX write is the run already.
    for latex in [
        r"\sum{}_{a}\mathinner{==}",
        r"\sum{}_x\mathinner{\times\&\nabla}",
    ] {
        let once = latex_via_mathml(latex);
        assert_eq!(latex_via_mathml(&once), once, "{latex}");
    }
    assert_eq!(
        latex_via_mathml(r"\sum{}_{a}\mathinner{==}"),
        r"\sum {{}_{a}\mathord{==}}"
    );
}
