//! A row or font run written inline can make the reader's list longer
//! than any one list the writer received.

use mathema::Format::{LaTeX, UnicodeMath};
use mathema::ast::{
    ColumnAlign, LimitStyle, MathExpr, MathNode, OperatorAttr, SymbolKind, TextStyle,
};
use mathema::writer::{Writer, mathml::MathmlWriter, unicode_math::UnicodeMathWriter};
use mathema::{
    AstArena, CompactExpr, Config, Error, LimitKind, OutputLimits, convert, from_latex,
    from_unicode_math,
};

const MAX: usize = AstArena::MAX_CHILDREN;

fn list_error<T>(result: mathema::Result<T>) {
    assert!(matches!(
        result,
        Err(Error::LimitExceeded {
            kind: LimitKind::ListLength,
            limit: MAX,
            ..
        })
    ));
}

fn stable(written: &str, roots: usize) {
    let read = from_unicode_math(written).unwrap();
    assert_eq!(usize::from(read.compact_expr().roots.len()), roots);
    assert!(read.to_unicode_math().unwrap() == written);
    assert!(convert(written, UnicodeMath, UnicodeMath).unwrap() == written);
}

// A styled run can omit ignored blanks before quoted separators. On
// reread it is an ordinary list and the next write supplies the blanks.
fn check_units(written: &str, roots: usize) {
    let read = from_unicode_math(written).unwrap();
    assert_eq!(usize::from(read.compact_expr().roots.len()), roots);
    let next = read.to_unicode_math().unwrap();
    assert!(from_unicode_math(&next).unwrap().to_mathml().unwrap() == read.to_mathml().unwrap());
    stable(&next, roots);
}

fn check_writers(expr: &CompactExpr, expected: &str) {
    let config = Config::default();
    assert!(UnicodeMathWriter::write_compact(expr, &config).unwrap() == expected);
    assert!(UnicodeMathWriter::write(&expr.to_math_expr().unwrap(), &config).unwrap() == expected);
}

#[test]
fn absorbed_parentheses_at_the_list_limit() {
    for len in [MAX - 1, MAX] {
        let row = "+".repeat(len);
        let input = format!("⬌({row})x");
        let expected = if len == MAX {
            format!("〖{row}〗x")
        } else {
            format!("{row}x")
        };
        let parsed = from_unicode_math(&input).unwrap();
        assert!(convert(&input, UnicodeMath, UnicodeMath).unwrap() == expected);
        assert!(parsed.to_unicode_math().unwrap() == expected);
        check_writers(parsed.compact_expr(), &expected);
        stable(&expected, if len == MAX { 2 } else { MAX });
        if len == MAX {
            assert!(
                parsed.to_mathml().unwrap()
                    == from_unicode_math(&expected).unwrap().to_mathml().unwrap()
            );
        }
    }
}

#[test]
fn repeated_styled_units_at_the_list_limit() {
    // Each item adds a digit, a thin space and the previous unit. The
    // quoted separators each add one more node between adjacent items.
    let mut input = "x".repeat(15);
    for n in [8, 8, 7, 8] {
        let list = &"1;2;3;4;5;6;7;8"[..2 * n - 1];
        input = format!(r"\SIlist{{{list}}}{{{input}}}");
    }
    let fitting = convert(&input, LaTeX, UnicodeMath).unwrap();
    check_units(&fitting, MAX);
    check_writers(from_latex(&input).unwrap().compact_expr(), &fitting);
    input.push('x');
    assert_eq!(input.len(), 118);
    let written = convert(&input, LaTeX, UnicodeMath).unwrap();
    assert!(written == format!("〖{fitting}〗x"));
    check_writers(from_latex(&input).unwrap().compact_expr(), &written);
    check_units(&written, 2);
    // Project the units alone through the normal UnicodeMath spelling
    // (which loses upright font changes). The outer row and the final
    // letter must then have exactly the MathML of the grouped result.
    let units = from_unicode_math(&fitting)
        .unwrap()
        .compact_expr()
        .to_math_expr()
        .unwrap();
    let original = MathExpr::inline(vec![
        MathNode::Row(units.into_nodes()),
        MathNode::Identifier("x".into()),
    ]);
    assert!(
        MathmlWriter::write(&original, &Config::default()).unwrap()
            == from_unicode_math(&written).unwrap().to_mathml().unwrap()
    );
    convert(&written, UnicodeMath, LaTeX).unwrap();
}

#[test]
fn ordinary_styled_run_keeps_its_group_within_output_limits() {
    let expr = MathExpr::inline(vec![
        MathNode::Styled(TextStyle::Bold, vec![MathNode::Identifier("x".repeat(MAX))]),
        MathNode::Identifier("y".into()),
    ]);
    let compact = CompactExpr::from_math_expr(&expr).unwrap();
    let expected = format!("〖{}〗y", "𝐱".repeat(MAX));
    check_writers(&compact, &expected);
    stable(&expected, 2);
    // UnicodeMath spells the font with math-alphabet characters. Compare
    // MathML with that projection of the same source run.
    let projected = MathExpr::inline(vec![
        MathNode::Row(vec![MathNode::Identifier("𝐱".into()); MAX]),
        MathNode::Identifier("y".into()),
    ]);
    assert!(
        MathmlWriter::write(&projected, &Config::default()).unwrap()
            == from_unicode_math(&expected).unwrap().to_mathml().unwrap()
    );
    let write = |limit| {
        UnicodeMathWriter::write_compact_with_limits(
            &compact,
            &Config::default(),
            &OutputLimits::with_max_bytes(limit),
        )
    };
    assert!(write(expected.len()).unwrap() == expected);
    assert!(matches!(
        write(expected.len() - 1),
        Err(Error::OutputLimit { .. })
    ));
}

#[test]
fn ambiguous_or_indivisible_lists_fail_while_writing() {
    // A prime can bind to an inserted group. A single long identifier
    // has no source group to preserve. A nested list must also fit.
    let long = || MathNode::Identifier("x".repeat(MAX + 1));
    for nodes in [
        vec![
            MathNode::Row(vec![MathNode::Identifier("x".repeat(MAX))]),
            MathNode::Symbol(SymbolKind::Ordinary, "′".into()),
        ],
        // The styled run inherits the relation's class. Grouping it
        // would turn it into an ordinary atom next to the letter.
        vec![
            MathNode::Identifier("y".into()),
            MathNode::Styled(
                TextStyle::Normal,
                vec![
                    MathNode::Symbol(SymbolKind::Relation, "=".into()),
                    MathNode::Identifier("x".repeat(MAX - 1)),
                ],
            ),
        ],
        vec![long()],
        vec![MathNode::Sqrt(Box::new(long()))],
        // Retaining the group still leaves its own list too long.
        vec![
            MathNode::Row(vec![long()]),
            MathNode::Identifier("y".into()),
        ],
    ] {
        let expr = MathExpr::inline(nodes);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let config = Config::default().with_max_nodes(None);
        list_error(UnicodeMathWriter::write(&expr, &config));
        list_error(UnicodeMathWriter::write_compact(&compact, &config));
    }
}

#[test]
fn bytes_and_total_nodes_do_not_bound_one_list() {
    let text = "+".repeat(MAX + 1);
    let quoted = format!("\"{text}\"");
    stable(&quoted, 1);
    let row = "x".repeat(MAX);
    let separate = format!("〖{row}〗〖{row}〗");
    stable(&separate, 2);
}

#[test]
fn ranges_group_their_styled_units_even_inside_a_lone_outer_row() {
    let prefix = r"\SIrange{1}{2}{".repeat(5) + &r"\qtylist{1;2;3;4;5;6;7;8}{".repeat(2);
    for n in [28, 29] {
        let input = format!("{prefix}{}{}", "m".repeat(n), "}".repeat(7));
        let written = convert(&input, LaTeX, UnicodeMath).unwrap();
        check_writers(from_latex(&input).unwrap().compact_expr(), &written);
        check_units(&written, if n == 28 { 64_123 } else { 7 });
    }
}

#[test]
fn counting_does_not_apply_reader_budgets() {
    let expr = MathExpr::inline(vec![
        MathNode::Row(vec![MathNode::Identifier("x".repeat(MAX))]),
        MathNode::Identifier("y".into()),
    ]);
    let compact = CompactExpr::from_math_expr(&expr).unwrap();
    let config = Config::default().with_max_depth(1).with_max_nodes(Some(3));
    let control = mathema::RequestControl::with_max_work(1000);
    let written = control
        .scope(|| UnicodeMathWriter::write_compact(&compact, &config))
        .unwrap();
    assert!(written == format!("〖{}〗y", "x".repeat(MAX)));
    assert!(UnicodeMathWriter::write(&expr, &config).unwrap() == written);
}

#[test]
fn a_space_can_write_several_operands() {
    // Each two-em space writes as two U+2003 characters.
    let spaces = vec![MathNode::Space(mathema::ast::Rational::new(2, 1)); MAX / 2 + 1];
    let expr = MathExpr::inline(spaces);
    let compact = CompactExpr::from_math_expr(&expr).unwrap();
    let config = Config::default();
    list_error(UnicodeMathWriter::write(&expr, &config));
    list_error(UnicodeMathWriter::write_compact(&compact, &config));
}

#[test]
fn separate_lists_keep_the_normal_spelling_and_work_budget() {
    let x = "x".repeat(60_000);
    let sqrt = MathNode::Sqrt(Box::new(MathNode::Identifier(x.clone())));
    for n in [2, 15, 20] {
        let mut nodes = vec![sqrt.clone(); n];
        nodes.push(MathNode::Styled(
            TextStyle::Bold,
            vec![
                MathNode::Identifier("a".into()),
                MathNode::Text(TextStyle::Normal, "t".into()),
            ],
        ));
        nodes.push(MathNode::Identifier("y".into()));
        let expr = MathExpr::inline(nodes);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let expected = format!("{} 𝐚\"𝐭\"y", format!("√({x})").repeat(n));
        check_writers(&compact, &expected);
        let config = Config::default().with_max_nodes(Some(100));
        let control = mathema::RequestControl::with_max_work(1000);
        let written = control
            .scope(|| UnicodeMathWriter::write_compact(&compact, &config))
            .unwrap();
        assert!(written == expected);
    }
    // Bare text before quoted text is quoted once all is written. That
    // edit keeps the counts of the roots before it.
    let tail = vec![
        MathNode::Identifier("☃".into()),
        MathNode::Text(TextStyle::Normal, "t".into()),
    ];
    let small =
        UnicodeMathWriter::write(&MathExpr::inline(tail.clone()), &Config::default()).unwrap();
    assert!(small == "\"☃\" \"t\"");
    let mut nodes = vec![sqrt.clone(); 2];
    nodes.extend(tail);
    let expr = MathExpr::inline(nodes);
    check_writers(
        &CompactExpr::from_math_expr(&expr).unwrap(),
        &format!("{}{small}", format!("√({x})").repeat(2)),
    );
    let text = "a".repeat(4_000_000);
    let expr = MathExpr::inline(vec![MathNode::Text(TextStyle::Normal, text.clone())]);
    check_writers(
        &CompactExpr::from_math_expr(&expr).unwrap(),
        &format!("\"{text}\""),
    );
}

fn refuse(nodes: Vec<MathNode>) {
    let expr = MathExpr::inline(nodes);
    let compact = CompactExpr::from_math_expr(&expr).unwrap();
    let config = Config::default();
    list_error(UnicodeMathWriter::write(&expr, &config));
    list_error(UnicodeMathWriter::write_compact(&compact, &config));
}

#[test]
fn grouping_cannot_create_an_accent_function_or_number_boundary() {
    let styled =
        |s: &str| MathNode::Styled(TextStyle::Normal, vec![MathNode::Identifier(s.into())]);
    let tail = |n| MathNode::Identifier("x".repeat(n));
    for mark in [
        '\u{345}', '\u{363}', '\u{5b0}', '\u{64b}', '\u{e34}', '\u{903}',
    ] {
        refuse(vec![
            styled("ab"),
            MathNode::Identifier(mark.into()),
            tail(MAX - 1),
        ]);
    }
    // On the exact fit the mark attaches only to the b, as on main.
    for mark in ['\u{345}', '\u{363}'] {
        let expr = MathExpr::inline(vec![
            styled("ab"),
            MathNode::Identifier(mark.into()),
            tail(MAX - 2),
        ]);
        let expected = format!("ab{mark}{}", "x".repeat(MAX - 2));
        check_writers(&CompactExpr::from_math_expr(&expr).unwrap(), &expected);
        assert!(
            from_unicode_math(&expected)
                .unwrap()
                .to_mathml()
                .unwrap()
                .contains("<mover accent=\"true\"><mi>b</mi>")
        );
    }
    for word in ["log", "1sin", "xlim"] {
        refuse(vec![styled(word), tail(MAX - word.len() + 1)]);
    }
    refuse(vec![
        styled("x1"),
        MathNode::Number("2".into()),
        tail(MAX - 1),
    ]);
}

#[test]
fn joined_digits_functions_and_scripts_still_fit() {
    for node in [
        MathNode::Number("1".repeat(MAX + 10)),
        MathNode::Operator(OperatorAttr::new("sin", LimitStyle::Default)),
        MathNode::superscript(
            MathNode::Identifier("y".into()),
            MathNode::Number("2".into()),
        ),
    ] {
        let expr = MathExpr::inline(vec![MathNode::Identifier("x".repeat(MAX - 1)), node]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let config = Config::default().with_max_nodes(Some(10));
        let control = mathema::RequestControl::with_max_work(1000);
        let written = control
            .scope(|| UnicodeMathWriter::write_compact(&compact, &config))
            .unwrap();
        assert!(UnicodeMathWriter::write(&expr, &config).unwrap() == written);
        assert!(!written.contains('〖'));
        assert_eq!(
            usize::from(
                from_unicode_math(&written)
                    .unwrap()
                    .compact_expr()
                    .roots
                    .len()
            ),
            MAX
        );
    }
}

#[test]
fn matrix_padding_and_cell_contents_are_separate_lists() {
    let one = vec![MathNode::Number("1".into())];
    for n in [255, 256] {
        let mut rows = vec![vec![one.clone()]; n];
        rows[0] = vec![one.clone(); 256];
        let expr = MathExpr::inline(vec![MathNode::array(
            vec![ColumnAlign::Center; 256],
            rows,
            None,
            false,
        )]);
        let result = UnicodeMathWriter::write(&expr, &Config::default());
        if n == 256 {
            list_error(result);
            list_error(CompactExpr::from_math_expr(&expr));
        } else {
            let written = result.unwrap();
            check_writers(&CompactExpr::from_math_expr(&expr).unwrap(), &written);
            from_unicode_math(&written).unwrap();
        }
    }
    let cell = vec![MathNode::Identifier("x".repeat(MAX))];
    let table = |cells| MathNode::array(vec![ColumnAlign::Center; 2], vec![cells], None, false);
    let expr = MathExpr::inline(vec![table(vec![cell.clone(), cell.clone()])]);
    let row = "x".repeat(MAX);
    check_writers(
        &CompactExpr::from_math_expr(&expr).unwrap(),
        &format!("■({row}&{row})"),
    );
    let mut long = cell;
    long.push(MathNode::Identifier("y".into()));
    refuse(vec![table(vec![one, long])]);
}

#[test]
fn a_group_of_letters_and_numbers_preserves_mathml() {
    let mut row = vec![MathNode::Identifier("x".into()); MAX - 2];
    row.push(MathNode::Number("12".into()));
    row.push(MathNode::Identifier("z".into()));
    let expr = MathExpr::inline(vec![MathNode::Row(row), MathNode::Identifier("y".into())]);
    let expected = format!("〖{}12z〗y", "x".repeat(MAX - 2));
    check_writers(&CompactExpr::from_math_expr(&expr).unwrap(), &expected);
    assert!(
        MathmlWriter::write(&expr, &Config::default()).unwrap()
            == from_unicode_math(&expected).unwrap().to_mathml().unwrap()
    );
}

#[test]
fn matrix_syntax_in_verbatim_operator_names_is_also_bounded() {
    let name = format!("■({}{}x)", "&".repeat(255), "@".repeat(255));
    assert!(name.len() < MAX);
    list_error(convert(
        &format!(r"\operatorname{{{name}}}"),
        LaTeX,
        UnicodeMath,
    ));
    let op = MathNode::Operator(OperatorAttr::new(&name, LimitStyle::Default));
    refuse(vec![op.clone()]);
    refuse(vec![MathNode::Identifier("α".repeat(33_000)), op]);
    let literal = MathExpr::inline(vec![MathNode::Text(TextStyle::Normal, name.clone())]);
    check_writers(
        &CompactExpr::from_math_expr(&literal).unwrap(),
        &format!("\"{name}\""),
    );
}

#[test]
fn nested_overflow_is_checked_even_beside_large_siblings() {
    let root = |n| MathNode::Sqrt(Box::new(MathNode::Identifier("x".repeat(n))));
    let mut nodes = vec![root(60_000); 20];
    nodes.push(root(MAX + 1));
    refuse(nodes);
    let mut nodes = vec![root(60_000); 20];
    nodes.push(MathNode::Identifier("x".repeat(MAX - 20)));
    let fitting = MathExpr::inline(nodes.clone());
    // The writer sets the letters apart from the last root with a blank,
    // which the reader ignores.
    let expected = format!(
        "{} {}",
        format!("√({})", "x".repeat(60_000)).repeat(20),
        "x".repeat(MAX - 20)
    );
    check_writers(&CompactExpr::from_math_expr(&fitting).unwrap(), &expected);
    nodes.push(MathNode::Identifier("y".into()));
    refuse(nodes);
}

// A fence side that is no delimiter is a symbol after `├` or `┤`. Written
// bare, `"` would pair with the next quote and `&` or `@` would add a cell
// or a row, past what the writer counted.
#[test]
fn fence_sides_that_are_syntax_are_escaped() {
    let long = format!(r#"\left.a\right" \text{{{}}}"#, "y".repeat(70_000));
    let written = convert(&long, LaTeX, UnicodeMath).unwrap();
    // The fence, its side as a symbol, and the text kept whole.
    let read = from_unicode_math(&written).unwrap();
    assert_eq!(usize::from(read.compact_expr().roots.len()), 3);
    assert!(
        read.to_mathml()
            .unwrap()
            .contains(&format!("<mtext>{}", "y".repeat(70_000)))
    );
    let matrix = format!(
        r"\begin{{matrix}}{}{}\end{{matrix}}",
        r"\left.a\right\&".repeat(256),
        r"\\1".repeat(255)
    );
    let written = convert(&matrix, LaTeX, UnicodeMath).unwrap();
    let read = from_unicode_math(&written).unwrap().to_mathml().unwrap();
    let source = from_latex(&matrix).unwrap().to_mathml().unwrap();
    for tag in ["</mtr>", "</mtd>"] {
        assert!(source.matches(tag).count() > 1);
        assert_eq!(read.matches(tag).count(), source.matches(tag).count());
    }

    // Small cases keep their text, cells and rows.
    for (latex, mathml) in [
        (r"\left.a\right\& b", None),
        (
            r"\begin{matrix}\left.a\right\& & b\end{matrix}",
            Some("</mtd>"),
        ),
        (r#"\left.a\right" \text{bc}"#, Some("<mtext>bc</mtext>")),
        (
            r"\begin{matrix}\left.a\right@ & b\end{matrix}",
            Some("</mtr>"),
        ),
    ] {
        let parsed = from_latex(latex).unwrap();
        let written = parsed.to_unicode_math().unwrap();
        let reread = from_unicode_math(&written).unwrap().to_mathml().unwrap();
        if let Some(tag) = mathml {
            assert!(parsed.to_mathml().unwrap().contains(tag), "{latex}");
            assert_eq!(
                reread.matches(tag).count(),
                parsed.to_mathml().unwrap().matches(tag).count(),
                "{latex}: {written}"
            );
        }
        // The side reads back as a symbol after an empty side. The next
        // write may set it apart with a blank, which changes nothing.
        let again = from_unicode_math(&written)
            .unwrap()
            .to_unicode_math()
            .unwrap();
        let reread_again = from_unicode_math(&again).unwrap();
        assert!(
            reread_again.to_mathml().unwrap() == reread,
            "{latex}: {written} then {again}"
        );
        assert!(reread_again.to_unicode_math().unwrap() == again);
    }
}

#[test]
fn an_undefined_name_ending_in_a_backslash_keeps_its_quote() {
    let nodes = vec![
        MathNode::undefined_command("q\\".into(), vec![]),
        MathNode::Text(TextStyle::Normal, "x".repeat(70_000)),
        MathNode::Text(TextStyle::Normal, "z".into()),
    ];
    let expr = MathExpr::inline(nodes);
    let written = UnicodeMathWriter::write(&expr, &Config::default()).unwrap();
    assert!(written.starts_with(r#""q\\""#));
    check_writers(&CompactExpr::from_math_expr(&expr).unwrap(), &written);
    from_unicode_math(&written).unwrap();
}

#[test]
fn fence_side_digits_and_middle_separators_stay_symbols() {
    use mathema::ast::FencedItem;
    let fenced = |open: &str, close: &str, items: Vec<FencedItem>| {
        MathNode::fenced(open.into(), close.into(), items)
    };
    let a = || FencedItem::Element(MathNode::Identifier("a".into()));
    // A digit after `┤` would be a size.
    let expr = MathExpr::inline(vec![fenced("", "1", vec![a()])]);
    let written = UnicodeMathWriter::write(&expr, &Config::default()).unwrap();
    check_writers(&CompactExpr::from_math_expr(&expr).unwrap(), &written);
    assert!(
        from_unicode_math(&written)
            .unwrap()
            .to_mathml()
            .unwrap()
            .contains("<mn>1</mn>"),
        "{written}"
    );
    // A separator glyph after `║` is a symbol, even a quote or a cell or
    // row separator, inside a matrix and before long text.
    for middle in ["&", "@", "\""] {
        let cell = vec![fenced(
            "(",
            ")",
            vec![a(), FencedItem::Middle(middle.into()), a()],
        )];
        let rows = vec![vec![cell.clone(); 16]; 16];
        let matrix = MathNode::array(vec![ColumnAlign::Center; 16], rows, None, false);
        let text = MathNode::Text(TextStyle::Normal, "y".repeat(70_000));
        let expr = MathExpr::inline(vec![matrix, cell[0].clone(), text]);
        let written = UnicodeMathWriter::write(&expr, &Config::default()).unwrap();
        check_writers(&CompactExpr::from_math_expr(&expr).unwrap(), &written);
        let read = from_unicode_math(&written).unwrap().to_mathml().unwrap();
        assert_eq!(read.matches("</mtd>").count(), 16 * 16, "{middle}");
        assert!(read.contains(&format!("<mtext>{}", "y".repeat(70_000))));
    }
}
