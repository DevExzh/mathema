//! A script whose base writes as nothing, or only as white space, would
//! join a script of its kind on what the writer wrote before it, which is a
//! double script (TeX's "Double subscript"), and the reader refuses it. The
//! writer gives such a base `{}`. These trees put bases that write as little
//! as possible (empty rows, white space, empty text, empty groups, style
//! switches, phantoms) under every kind of script, after scripts of every
//! kind, and check that what is written reads back in Strict mode, in every
//! profile.

use mathema::ast::normalize::normalize_expr;
use mathema::ast::*;
use mathema::error::{Config, LatexProfile, UndefinedCommands};
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;
use proptest::prelude::*;

fn configs() -> [Config; 3] {
    [
        Config::default(),
        Config::default().with_latex_profile(LatexProfile::PdfLaTeX),
        Config::default().with_undefined_commands(UndefinedCommands::Keep),
    ]
}

/// `nodes` written in each profile reads back strictly, and so does what is
/// written for that. Returns how many of the attempted writes succeeded and
/// were checked, and how many were attempted.
fn check(nodes: Vec<MathNode>) -> Result<(usize, usize), String> {
    let mut normalized = MathExpr::new(nodes.clone(), DisplayStyle::default());
    normalize_expr(&mut normalized).unwrap();
    let (mut checked, mut attempted) = (0, 0);
    for nodes in [nodes, normalized.into_nodes()] {
        let expr = MathExpr::new(nodes, DisplayStyle::default());
        for config in configs() {
            attempted += 1;
            let Ok(latex) = LatexWriter::write(&expr, &config) else {
                continue;
            };
            checked += 1;
            let read = mathema::from_latex(&latex).map_err(|e| format!("{latex:?}: {e}"))?;
            let again = read.to_latex().map_err(|e| format!("{latex:?}: {e}"))?;
            mathema::from_latex(&again).map_err(|e| format!("{latex:?} => {again:?}: {e}"))?;
        }
    }
    Ok((checked, attempted))
}

/// White space, possibly none.
fn blank_text() -> impl Strategy<Value = String> {
    prop::sample::select(vec!["", " ", "\t", "\n", "  ", " \t\n", "\r"]).prop_map(String::from)
}

/// A node that writes as little as possible.
fn blank() -> impl Strategy<Value = MathNode> {
    let kinds = prop::sample::select(vec![
        SymbolKind::Ordinary,
        SymbolKind::BinaryOp,
        SymbolKind::Relation,
        SymbolKind::Punctuation,
        SymbolKind::Open,
        SymbolKind::Close,
        SymbolKind::LargeOp,
    ]);
    prop_oneof![
        Just(MathNode::Row(vec![])),
        Just(MathNode::Row(vec![MathNode::Row(vec![])])),
        blank_text().prop_map(MathNode::Number),
        blank_text().prop_map(MathNode::Identifier),
        blank_text().prop_map(|s| MathNode::Text(TextStyle::Normal, s)),
        (kinds, blank_text()).prop_map(|(kind, s)| MathNode::Symbol(kind, s)),
        blank_text().prop_map(|s| MathNode::Row(vec![MathNode::Number(s)])),
        (0u8..4).prop_map(MathNode::StyleSwitch),
        Just(MathNode::Styled(TextStyle::Bold, vec![])),
        Just(MathNode::Phantom(
            Box::new(MathNode::Row(vec![])),
            PhantomKind::Full
        )),
        Just(MathNode::color("red".into(), MathNode::Row(vec![]))),
        Just(MathNode::math_atom(
            MathAtomType::Ord,
            MathNode::Row(vec![])
        )),
        Just(MathNode::Space(Rational::new(0, 1))),
        Just(MathNode::scaled(Rational::new(6, 5), MathNode::Row(vec![]))),
        Just(MathNode::Symbol(SymbolKind::Ordinary, "\u{2062}".into())),
    ]
}

/// A script argument or ordinary base.
fn small() -> impl Strategy<Value = MathNode> {
    prop_oneof![
        Just(MathNode::Identifier("x".into())),
        Just(MathNode::Number("1".into())),
        Just(MathNode::Symbol(SymbolKind::Ordinary, "\\".into())),
        Just(MathNode::Symbol(SymbolKind::BinaryOp, "+".into())),
        Just(MathNode::Symbol(SymbolKind::Ordinary, "′".into())),
        blank(),
    ]
}

fn node() -> impl Strategy<Value = MathNode> {
    let leaf = prop_oneof![blank(), small()];
    let limits = prop::sample::select(vec![
        LimitStyle::Default,
        LimitStyle::AboveBelow,
        LimitStyle::SubSup,
    ]);
    let op = prop::sample::select(vec!['∑', '∫', '\\', 'x', '⋃', '∮']);
    leaf.prop_recursive(3, 24, 4, move |inner| {
        let opt = prop::option::of(inner.clone());
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(MathNode::Row),
            (inner.clone(), inner.clone()).prop_map(|(b, s)| MathNode::subscript(b, s)),
            (inner.clone(), inner.clone()).prop_map(|(b, s)| MathNode::superscript(b, s)),
            (inner.clone(), inner.clone(), inner.clone())
                .prop_map(|(b, s, t)| MathNode::sub_sup(b, s, t)),
            (inner.clone(), opt.clone(), opt.clone())
                .prop_map(|(b, s, t)| MathNode::pre_scripts(b, s, t)),
            (op.clone(), opt.clone(), opt, inner.clone(), limits.clone())
                .prop_map(|(op, s, t, body, l)| MathNode::nary(op, s, t, body, l)),
            (
                prop::sample::select(vec!["lim", "f", "max"]),
                limits.clone(),
                inner.clone()
            )
                .prop_map(|(name, l, s)| MathNode::subscript(
                    MathNode::Operator(OperatorAttr::new(name.to_string(), l)),
                    s
                )),
            (inner.clone(), inner.clone(), any::<bool>()).prop_map(|(b, s, over)| if over {
                MathNode::overscript(b, s, false)
            } else {
                MathNode::underscript(b, s, true)
            }),
            (inner.clone(), any::<bool>()).prop_map(|(x, bold)| MathNode::Styled(
                if bold {
                    TextStyle::Bold
                } else {
                    TextStyle::Normal
                },
                vec![x]
            )),
            inner
                .clone()
                .prop_map(|x| MathNode::color("blue".into(), x)),
            inner.prop_map(|x| MathNode::fenced(
                "(".into(),
                ")".into(),
                vec![FencedItem::Element(x)]
            )),
        ]
    })
}

/// A write the writer refuses checks nothing, so the run counts the writes it
/// checked and fails if too few were: a writer that refused every tree would
/// otherwise pass.
#[test]
fn blank_script_bases_make_no_double_script() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let (checked, attempted) = (AtomicUsize::new(0), AtomicUsize::new(0));
    proptest!(ProptestConfig::with_cases(4096), |(nodes in prop::collection::vec(node(), 1..5))| {
        match check(nodes) {
            Ok((done, tried)) => {
                checked.fetch_add(done, Relaxed);
                attempted.fetch_add(tried, Relaxed);
            },
            Err(failure) => prop_assert!(false, "{}", failure),
        }
    });
    let (checked, attempted) = (checked.into_inner(), attempted.into_inner());
    eprintln!("checked {checked} of {attempted} writes");
    assert!(
        checked * 10 >= attempted * 9,
        "only {checked} of {attempted} writes succeeded and were checked"
    );
}

/// The case proptest found (`any_characters_stay_characters`): an n-ary
/// operator's subscript, then a body whose subscript is on a number that is
/// only white space, was written `\mathop{\char`\\}_{…} _{…}`.
#[test]
fn white_space_base_after_operator_scripts_is_braced() {
    let nodes = vec![MathNode::nary(
        '\\',
        Some(MathNode::Symbol(SymbolKind::BinaryOp, "\\".into())),
        None,
        MathNode::subscript(
            MathNode::Number("\t".into()),
            MathNode::Symbol(SymbolKind::Ordinary, "\\".into()),
        ),
        LimitStyle::Default,
    )];
    check(nodes).unwrap();
}
