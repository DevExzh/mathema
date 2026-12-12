//! A row or font run written inline can make the reader's list longer
//! than any one list the writer received.

use mathema::Format::{LaTeX, UnicodeMath};
use mathema::ast::{MathExpr, MathNode, SymbolKind, TextStyle};
use mathema::writer::{Writer, unicode_math::UnicodeMathWriter};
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

fn check_writers(expr: &CompactExpr, expected: &str) {
    let config = Config::default();
    assert!(UnicodeMathWriter::write_compact(expr, &config).unwrap() == expected);
    assert!(UnicodeMathWriter::write(&expr.to_math_expr(), &config).unwrap() == expected);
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
    stable(&fitting, MAX);
    check_writers(from_latex(&input).unwrap().compact_expr(), &fitting);
    input.push('x');
    assert_eq!(input.len(), 118);
    let written = convert(&input, LaTeX, UnicodeMath).unwrap();
    assert!(written == format!("〖{fitting}〗x"));
    check_writers(from_latex(&input).unwrap().compact_expr(), &written);
    stable(&written, 2);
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
        stable(&written, if n == 28 { 64_123 } else { 7 });
    }
}

#[test]
fn readback_and_grouping_observe_the_request_limits() {
    let expr = MathExpr::inline(vec![
        MathNode::Row(vec![MathNode::Identifier("x".repeat(MAX))]),
        MathNode::Identifier("y".into()),
    ]);
    let compact = CompactExpr::from_math_expr(&expr).unwrap();
    // The grouped spelling takes a level for the ordinary atom around
    // the row. It cannot fit the depth of the original tree.
    let config = Config::default().with_max_depth(1);
    assert!(matches!(
        UnicodeMathWriter::write_compact(&compact, &config),
        Err(Error::LimitExceeded {
            kind: LimitKind::Depth,
            limit: 1,
            ..
        })
    ));
    // Writing two identifiers fits easily. Counting the operands they
    // produce must itself stop at the request's work limit.
    let control = mathema::RequestControl::with_max_work(1000);
    let stopped = control.scope(|| UnicodeMathWriter::write_compact(&compact, &Config::default()));
    assert!(matches!(
        stopped,
        Err(Error::LimitExceeded {
            kind: LimitKind::Work,
            limit: 1000,
            ..
        })
    ));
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
