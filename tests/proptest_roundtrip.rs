use mathema::ast::*;
use mathema::error::Config;
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::reader::mathml::MathmlReader;
use mathema::reader::mtef::MtefReader;
use mathema::reader::omml::OmmlReader;
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;
use mathema::writer::mathml::MathmlWriter;
use mathema::writer::mtef::MtefWriter;
use mathema::writer::omml::OmmlWriter;
use mathema::writer::unicode_math::UnicodeMathWriter;
use proptest::prelude::*;

mod common;

// =========================================================================
// Strategies for generating AST types
// =========================================================================

fn arb_text_style() -> impl Strategy<Value = TextStyle> {
    prop_oneof![
        Just(TextStyle::Normal),
        Just(TextStyle::Bold),
        Just(TextStyle::Italic),
        Just(TextStyle::BoldItalic),
        Just(TextStyle::Monospace),
        Just(TextStyle::SansSerif),
        Just(TextStyle::SansSerifBold),
        Just(TextStyle::SansSerifItalic),
        Just(TextStyle::SansSerifBoldItalic),
        Just(TextStyle::DoubleStruck),
        Just(TextStyle::Script),
        Just(TextStyle::BoldScript),
        Just(TextStyle::Fraktur),
        Just(TextStyle::BoldFraktur),
    ]
}

fn arb_fraction_kind() -> impl Strategy<Value = FractionKind> {
    prop_oneof![
        Just(FractionKind::Normal),
        Just(FractionKind::Display),
        Just(FractionKind::Inline),
    ]
}

fn arb_limit_style() -> impl Strategy<Value = LimitStyle> {
    prop_oneof![
        Just(LimitStyle::Default),
        Just(LimitStyle::AboveBelow),
        Just(LimitStyle::SubSup),
    ]
}

fn arb_identifier() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("x".to_string()),
        Just("y".to_string()),
        Just("z".to_string()),
        Just("a".to_string()),
        Just("n".to_string()),
        Just("\u{03B1}".to_string()), // alpha
        Just("\u{03B2}".to_string()), // beta
    ]
}

fn arb_number() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("0".to_string()),
        Just("1".to_string()),
        Just("2".to_string()),
        Just("42".to_string()),
    ]
}

fn arb_operator_name() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("sin".to_string()),
        Just("cos".to_string()),
        Just("lim".to_string()),
    ]
}

fn arb_symbol_char() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("+".to_string()),
        Just("-".to_string()),
        Just("=".to_string()),
    ]
}

fn arb_nary_op() -> impl Strategy<Value = char> {
    prop_oneof![
        Just('\u{2211}'), // sum
        Just('\u{222B}'), // integral
        Just('\u{220F}'), // product
    ]
}

fn arb_stroke_kind() -> impl Strategy<Value = StrokeKind> {
    prop_oneof![
        Just(StrokeKind::Forward),
        Just(StrokeKind::Backward),
        Just(StrokeKind::Cross),
        Just(StrokeKind::Horizontal),
        Just(StrokeKind::Vertical),
    ]
}

fn arb_phantom_kind() -> impl Strategy<Value = PhantomKind> {
    prop_oneof![
        Just(PhantomKind::Full),
        Just(PhantomKind::Vertical),
        Just(PhantomKind::Horizontal),
        Just(PhantomKind::SmashBoth),
        Just(PhantomKind::SmashBottom),
        Just(PhantomKind::SmashTop),
    ]
}

fn arb_atom_type() -> impl Strategy<Value = MathAtomType> {
    prop_oneof![
        Just(MathAtomType::Ord),
        Just(MathAtomType::Op),
        Just(MathAtomType::Bin),
        Just(MathAtomType::Rel),
        Just(MathAtomType::Open),
        Just(MathAtomType::Close),
        Just(MathAtomType::Punct),
        Just(MathAtomType::Inner),
    ]
}

fn arb_space_basis() -> impl Strategy<Value = SpaceBasis> {
    prop_oneof![
        Just(SpaceBasis::TextEm),
        Just(SpaceBasis::MathMu),
        Just(SpaceBasis::Physical),
    ]
}

fn arb_column_align() -> impl Strategy<Value = ColumnAlign> {
    prop_oneof![
        Just(ColumnAlign::Left),
        Just(ColumnAlign::Center),
        Just(ColumnAlign::Right),
    ]
}

fn arb_operator_name_form() -> impl Strategy<Value = OperatorNameForm> {
    prop_oneof![
        Just(OperatorNameForm::Unstarred),
        arb_limit_style().prop_map(OperatorNameForm::Starred),
    ]
}

fn arb_span_boundaries() -> impl Strategy<Value = Vec<SpanBoundary>> {
    prop::collection::vec(
        prop_oneof![Just(SpanBoundary::SuppressGlue), Just(SpanBoundary::Rule)],
        0..=2,
    )
}

/// Generate a `MathNode` tree with bounded depth using `prop_recursive`. It
/// builds every `MathNode` variant except those in [`EXCLUDED_VARIANTS`]
/// (none at present), so the "writers never panic" properties exercise the
/// full AST. [`generator_covers_every_variant`] fails when a variant is added
/// to the AST without an arm here or an exclusion entry.
fn arb_math_node() -> impl Strategy<Value = MathNode> {
    let leaf = prop_oneof![
        arb_number().prop_map(MathNode::Number),
        arb_identifier().prop_map(MathNode::Identifier),
        arb_operator_name()
            .prop_map(|name| MathNode::Operator(OperatorAttr::new(name, LimitStyle::Default))),
        arb_symbol_char().prop_map(|s| MathNode::Symbol(SymbolKind::BinaryOp, s)),
        (arb_text_style(), arb_identifier()).prop_map(|(style, t)| MathNode::Text(style, t)),
        Just(MathNode::Space(Rational::new(1, 6))),
        Just(MathNode::rule(
            Rational::new(1, 2),
            Rational::new(2, 1),
            Rational::new(0, 1)
        )),
        (0u8..=9).prop_map(MathNode::SizeSwitch),
        Just(MathNode::LineBreak),
        (-6..=12i32, arb_space_basis())
            .prop_map(|(n, basis)| MathNode::explicit_space(Rational::new(n, 4), basis)),
        // 0-3 are the TeX declarations; 4 and 5 are MathML's display style
        // at script sizes, which the MathML reader produces.
        (0u8..=5).prop_map(MathNode::StyleSwitch),
        Just(MathNode::undefined_command("\\foo".to_string(), Vec::new())),
    ];

    // depth=3, desired_size=24, expected_branch_size=3
    leaf.prop_recursive(3, 24, 3, |inner| {
        prop_oneof![
            // Fraction
            2 => (arb_fraction_kind(), inner.clone(), inner.clone())
                .prop_map(|(kind, num, den)| MathNode::fraction(kind, num, den)),
            // Superscript
            2 => (inner.clone(), inner.clone())
                .prop_map(|(base, sup)| MathNode::superscript(base, sup)),
            // Subscript
            2 => (inner.clone(), inner.clone())
                .prop_map(|(base, sub)| MathNode::subscript(base, sub)),
            // SubSup
            1 => (inner.clone(), inner.clone(), inner.clone())
                .prop_map(|(base, sub, sup)| MathNode::sub_sup(base, sub, sup)),
            // PreScripts
            1 => (inner.clone(), inner.clone(), inner.clone())
                .prop_map(|(base, sub, sup)| MathNode::pre_scripts(base, Some(sub), Some(sup))),
            // Sqrt
            2 => inner.clone().prop_map(|inner| MathNode::Sqrt(Box::new(inner))),
            // Root
            1 => (inner.clone(), inner.clone())
                .prop_map(|(index, radicand)| MathNode::root(index, radicand)),
            // Fenced
            1 => inner.clone().prop_map(|inner| MathNode::fenced("(".to_string(), ")".to_string(), vec![FencedItem::Element(inner)])),
            // Nary
            1 => (arb_nary_op(), arb_limit_style(), inner.clone(), inner.clone(), inner.clone())
                .prop_map(|(op, limits, sub, sup, body)| MathNode::nary(op, Some(sub), Some(sup), body, limits)),
            // Row
            1 => prop::collection::vec(inner.clone(), 1..=3)
                .prop_map(MathNode::Row),
            // Accent
            1 => inner.clone().prop_map(|base| {
                // A hat.
                MathNode::accent(base, '\u{0302}', AccentPosition::Above, false)
            }),
            // Overscript
            1 => (inner.clone(), inner.clone())
                .prop_map(|(base, over)| MathNode::overscript(base, over, false)),
            // Underscript
            1 => (inner.clone(), inner.clone())
                .prop_map(|(base, under)| MathNode::underscript(base, under, false)),
            // UnderOver
            1 => (inner.clone(), inner.clone(), inner.clone())
                .prop_map(|(base, under, over)| MathNode::under_over(base, under, over, false)),
            // Styled
            1 => (arb_text_style(), inner.clone())
                .prop_map(|(style, inner)| MathNode::Styled(style, vec![inner])),
            // Phantom
            1 => (inner.clone(), arb_phantom_kind())
                .prop_map(|(inner, kind)| MathNode::Phantom(Box::new(inner), kind)),
            // Boxed
            1 => inner.clone().prop_map(|inner| MathNode::boxed(inner, None, None, mathema::ast::BoxShape::Auto)),
            // Cancel
            1 => (arb_stroke_kind(), inner.clone())
                .prop_map(|(stroke, content)| MathNode::cancel(stroke, content)),
            // Scaled
            1 => inner.clone().prop_map(|inner| MathNode::scaled(Rational::new(3, 2), inner)),
            // RaiseBox
            1 => inner.clone().prop_map(|inner| MathNode::raise_box(Rational::new(1, 4), None, None, inner)),
            // MathChoice
            1 => (inner.clone(), inner.clone(), inner.clone(), inner.clone())
                .prop_map(|(display, text, script, script_script)| MathNode::math_choice(display, text, script, script_script)),
            // MathAtom
            1 => (arb_atom_type(), inner.clone())
                .prop_map(|(atom_type, content)| MathNode::math_atom(atom_type, content)),
            // Attributed: on a node of its own, not on a list or a declaration
            1 => (inner.clone(), 1..=40i32).prop_map(|(n, points)| match n {
                MathNode::Row(_)
                | MathNode::Attributed { .. }
                | MathNode::SizeSwitch(_)
                | MathNode::StyleSwitch(_)
                | MathNode::LineBreak => n,
                n => MathNode::attributed(NodeAttrs::with_size(FontSize::Points(Rational::new(points, 1))), n),
            }),
            // Array (single cell, keeps the generator bounded)
            1 => inner.clone().prop_map(|n| MathNode::array(vec![ColumnAlign::Center], vec![vec![vec![n]]], None, false)),
            // Reflect
            1 => (inner.clone(), any::<bool>())
                .prop_map(|(content, text_mode)| MathNode::reflect(content, text_mode)),
            // Actuarial
            1 => (inner.clone(), any::<bool>())
                .prop_map(|(content, text_mode)| MathNode::actuarial(content, text_mode)),
            // Color
            1 => (prop::sample::select(vec!["red", "#00ff00"]), inner.clone())
                .prop_map(|(color, content)| MathNode::color(color.to_string(), content)),
            // Matrix (two cells in one row)
            1 => (
                prop_oneof![Just(MatrixKind::Matrix), Just(MatrixKind::SmallMatrix)],
                arb_column_align(),
                inner.clone(),
                inner.clone(),
            )
                .prop_map(|(kind, alignment, a, b)| MathNode::matrix(kind, alignment, vec![vec![vec![a], vec![b]]])),
            // StructuredOperator
            1 => (inner.clone(), arb_operator_name_form())
                .prop_map(|(content, form)| MathNode::structured_operator(content, form)),
            // AlignedCell, as the sole node of an array cell (its documented
            // place) or loose in a row
            1 => (arb_column_align(), inner.clone(), any::<bool>()).prop_map(|(alignment, content, in_cell)| {
                let cell = MathNode::aligned_cell(alignment, content);
                if in_cell {
                    MathNode::array(vec![ColumnAlign::Center], vec![vec![vec![cell]]], None, false)
                } else {
                    cell
                }
            }),
            // NativeArray, two columns whose first cell may be a SpannedCell
            1 => (
                (arb_column_align(), arb_column_align()),
                (inner.clone(), inner.clone(), inner.clone()),
                (any::<bool>(), any::<bool>()),
                (0u32..4, 0u32..4, 0u32..4, 0u32..4),
                prop::option::of((arb_column_align(), arb_span_boundaries(), arb_span_boundaries())),
            )
                .prop_map(|((left, right), (a, b, c), (add_jot, array_style), (col_seps, row_seps, dashed_col, dashed_row), span)| {
                    let first_row = match span {
                        Some((alignment, l, r)) => vec![vec![MathNode::spanned_cell(alignment, 2, l, r, a)]],
                        None => vec![vec![a], vec![b.clone()]],
                    };
                    MathNode::native_array(
                        vec![left, right],
                        vec![first_row, vec![vec![b], vec![c]]],
                        None,
                        add_jot,
                        array_style,
                        col_seps,
                        row_seps,
                        dashed_col,
                        dashed_row,
                    )
                }),
            // UndefinedCommand with brace-group arguments
            1 => prop::collection::vec(prop::collection::vec(inner.clone(), 0..=2), 1..=2)
                .prop_map(|arguments| MathNode::undefined_command("\\foo".to_string(), arguments)),
        ]
    })
}

fn arb_math_expr() -> impl Strategy<Value = MathExpr> {
    prop::collection::vec(arb_math_node(), 1..=3).prop_map(MathExpr::inline)
}

// =========================================================================
// Variant inventory: the generator must keep up with the AST
// =========================================================================

/// `MathNode` variants that [`arb_math_node`] deliberately never builds, each
/// with the reason. Add a variant here only when generating it would be
/// meaningless; a variant that breaks a property is a bug to fix instead.
const EXCLUDED_VARIANTS: &[(&str, &str)] = &[];

/// The name of `node`'s variant. `MathNode` is `#[non_exhaustive]`, so this
/// crate needs a wildcard arm; [`generator_covers_every_variant`] compares
/// the names here with the variants declared in `src/ast/mod.rs`, so a new
/// variant fails that test until it gets an arm here and in the generator
/// (or an [`EXCLUDED_VARIANTS`] entry).
fn variant_name(node: &MathNode) -> &'static str {
    match node {
        MathNode::Number(_) => "Number",
        MathNode::Identifier(_) => "Identifier",
        MathNode::Operator(_) => "Operator",
        MathNode::Symbol(..) => "Symbol",
        MathNode::Text(..) => "Text",
        MathNode::Space(_) => "Space",
        MathNode::ExplicitSpace { .. } => "ExplicitSpace",
        MathNode::Row(_) => "Row",
        MathNode::Fenced { .. } => "Fenced",
        MathNode::Subscript { .. } => "Subscript",
        MathNode::Superscript { .. } => "Superscript",
        MathNode::SubSup { .. } => "SubSup",
        MathNode::PreScripts { .. } => "PreScripts",
        MathNode::Overscript { .. } => "Overscript",
        MathNode::Underscript { .. } => "Underscript",
        MathNode::UnderOver { .. } => "UnderOver",
        MathNode::Fraction { .. } => "Fraction",
        MathNode::Sqrt(_) => "Sqrt",
        MathNode::Root { .. } => "Root",
        MathNode::Nary { .. } => "Nary",
        MathNode::Accent { .. } => "Accent",
        MathNode::Array { .. } => "Array",
        MathNode::Phantom(..) => "Phantom",
        MathNode::Reflect { .. } => "Reflect",
        MathNode::Rule { .. } => "Rule",
        MathNode::Boxed { .. } => "Boxed",
        MathNode::Actuarial { .. } => "Actuarial",
        MathNode::Cancel { .. } => "Cancel",
        MathNode::Scaled { .. } => "Scaled",
        MathNode::RaiseBox { .. } => "RaiseBox",
        MathNode::Styled(..) => "Styled",
        MathNode::MathChoice { .. } => "MathChoice",
        MathNode::StyleSwitch(_) => "StyleSwitch",
        MathNode::MathAtom { .. } => "MathAtom",
        MathNode::Color { .. } => "Color",
        MathNode::Matrix { .. } => "Matrix",
        MathNode::StructuredOperator { .. } => "StructuredOperator",
        MathNode::AlignedCell { .. } => "AlignedCell",
        MathNode::NativeArray { .. } => "NativeArray",
        MathNode::SpannedCell { .. } => "SpannedCell",
        MathNode::UndefinedCommand { .. } => "UndefinedCommand",
        MathNode::SizeSwitch(_) => "SizeSwitch",
        MathNode::LineBreak => "LineBreak",
        MathNode::Attributed { .. } => "Attributed",
        _ => "<a variant variant_name does not know>",
    }
}

/// Every variant name `variant_name` can return for a known variant.
const NAMED_VARIANTS: &[&str] = &[
    "Number",
    "Identifier",
    "Operator",
    "Symbol",
    "Text",
    "Space",
    "ExplicitSpace",
    "Row",
    "Fenced",
    "Subscript",
    "Superscript",
    "SubSup",
    "PreScripts",
    "Overscript",
    "Underscript",
    "UnderOver",
    "Fraction",
    "Sqrt",
    "Root",
    "Nary",
    "Accent",
    "Array",
    "Phantom",
    "Reflect",
    "Rule",
    "Boxed",
    "Actuarial",
    "Cancel",
    "Scaled",
    "RaiseBox",
    "Styled",
    "MathChoice",
    "StyleSwitch",
    "MathAtom",
    "Color",
    "Matrix",
    "StructuredOperator",
    "AlignedCell",
    "NativeArray",
    "SpannedCell",
    "UndefinedCommand",
    "SizeSwitch",
    "LineBreak",
    "Attributed",
];

/// The direct children of `node`.
fn child_nodes(node: &MathNode) -> Vec<&MathNode> {
    fn cells(rows: &[Vec<Vec<MathNode>>]) -> Vec<&MathNode> {
        rows.iter().flatten().flatten().collect()
    }
    match node {
        MathNode::Row(nodes) | MathNode::Styled(_, nodes) => nodes.iter().collect(),
        MathNode::Fenced { content, .. } => content
            .iter()
            .filter_map(|item| match item {
                FencedItem::Element(node) => Some(node),
                _ => None,
            })
            .collect(),
        MathNode::Subscript { base, sub, .. } => vec![&**base, &**sub],
        MathNode::Superscript { base, sup, .. } => vec![&**base, &**sup],
        MathNode::SubSup { base, sub, sup, .. } => vec![&**base, &**sub, &**sup],
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
            ..
        } => std::iter::once(&**base)
            .chain(pre_sub.as_deref())
            .chain(pre_sup.as_deref())
            .collect(),
        MathNode::Overscript { base, over, .. } => vec![&**base, &**over],
        MathNode::Underscript { base, under, .. } => vec![&**base, &**under],
        MathNode::UnderOver {
            base, under, over, ..
        } => vec![&**base, &**under, &**over],
        MathNode::Fraction { num, den, .. } => vec![&**num, &**den],
        MathNode::Sqrt(inner) | MathNode::Phantom(inner, _) => vec![&**inner],
        MathNode::Root {
            index, radicand, ..
        } => vec![&**index, &**radicand],
        MathNode::Nary { sub, sup, body, .. } => sub
            .as_deref()
            .into_iter()
            .chain(sup.as_deref())
            .chain(std::iter::once(&**body))
            .collect(),
        MathNode::Accent { base, .. } => vec![&**base],
        MathNode::Array { rows, .. }
        | MathNode::Matrix { rows, .. }
        | MathNode::NativeArray { rows, .. } => cells(rows),
        MathNode::Reflect { content, .. }
        | MathNode::Boxed { content, .. }
        | MathNode::Actuarial { content, .. }
        | MathNode::Cancel { content, .. }
        | MathNode::Scaled { content, .. }
        | MathNode::RaiseBox { content, .. }
        | MathNode::MathAtom { content, .. }
        | MathNode::Color { content, .. }
        | MathNode::StructuredOperator { content, .. }
        | MathNode::AlignedCell { content, .. }
        | MathNode::SpannedCell { content, .. }
        | MathNode::Attributed { content, .. } => vec![&**content],
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
            ..
        } => vec![&**display, &**text, &**script, &**script_script],
        MathNode::UndefinedCommand { arguments, .. } => arguments.iter().flatten().collect(),
        _ => Vec::new(),
    }
}

/// The direct children of `node`, to change.
fn child_nodes_mut(node: &mut MathNode) -> Vec<&mut MathNode> {
    fn cells(rows: &mut [Vec<Vec<MathNode>>]) -> Vec<&mut MathNode> {
        rows.iter_mut().flatten().flatten().collect()
    }
    match node {
        MathNode::Row(nodes) | MathNode::Styled(_, nodes) => nodes.iter_mut().collect(),
        MathNode::Fenced { content, .. } => content
            .iter_mut()
            .filter_map(|item| match item {
                FencedItem::Element(node) => Some(node),
                _ => None,
            })
            .collect(),
        MathNode::Subscript { base, sub, .. } => vec![&mut **base, &mut **sub],
        MathNode::Superscript { base, sup, .. } => vec![&mut **base, &mut **sup],
        MathNode::SubSup { base, sub, sup, .. } => vec![&mut **base, &mut **sub, &mut **sup],
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
            ..
        } => std::iter::once(&mut **base)
            .chain(pre_sub.as_deref_mut())
            .chain(pre_sup.as_deref_mut())
            .collect(),
        MathNode::Overscript { base, over, .. } => vec![&mut **base, &mut **over],
        MathNode::Underscript { base, under, .. } => vec![&mut **base, &mut **under],
        MathNode::UnderOver {
            base, under, over, ..
        } => vec![&mut **base, &mut **under, &mut **over],
        MathNode::Fraction { num, den, .. } => vec![&mut **num, &mut **den],
        MathNode::Sqrt(inner) | MathNode::Phantom(inner, _) => vec![&mut **inner],
        MathNode::Root {
            index, radicand, ..
        } => vec![&mut **index, &mut **radicand],
        MathNode::Nary { sub, sup, body, .. } => sub
            .as_deref_mut()
            .into_iter()
            .chain(sup.as_deref_mut())
            .chain(std::iter::once(&mut **body))
            .collect(),
        MathNode::Accent { base, .. } => vec![&mut **base],
        MathNode::Array { rows, .. }
        | MathNode::Matrix { rows, .. }
        | MathNode::NativeArray { rows, .. } => cells(rows),
        MathNode::Reflect { content, .. }
        | MathNode::Boxed { content, .. }
        | MathNode::Actuarial { content, .. }
        | MathNode::Cancel { content, .. }
        | MathNode::Scaled { content, .. }
        | MathNode::RaiseBox { content, .. }
        | MathNode::MathAtom { content, .. }
        | MathNode::Color { content, .. }
        | MathNode::StructuredOperator { content, .. }
        | MathNode::AlignedCell { content, .. }
        | MathNode::SpannedCell { content, .. }
        | MathNode::Attributed { content, .. } => vec![&mut **content],
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
            ..
        } => vec![
            &mut **display,
            &mut **text,
            &mut **script,
            &mut **script_script,
        ],
        MathNode::UndefinedCommand { arguments, .. } => arguments.iter_mut().flatten().collect(),
        _ => Vec::new(),
    }
}

/// `expr` without the two shapes whose heap form the compact representation
/// does not keep: dashed-rule bits without a rule are cleared (they are
/// ignored), and attributes on a cell wrapper are removed (`AstArena::add_attrs`
/// gives them to what the cell holds, so they come back elsewhere). Only the
/// identity property needs this; every other property sees both shapes.
fn compact_canonical(mut expr: MathExpr) -> MathExpr {
    fn canonical(node: &mut MathNode) {
        if let MathNode::Attributed { content, .. } = node
            && matches!(
                **content,
                MathNode::AlignedCell { .. } | MathNode::SpannedCell { .. }
            )
        {
            *node = std::mem::replace(&mut **content, MathNode::LineBreak);
        }
        if let MathNode::NativeArray {
            col_seps,
            row_seps,
            dashed_col_seps,
            dashed_row_seps,
            ..
        } = node
        {
            *dashed_col_seps &= *col_seps;
            *dashed_row_seps &= *row_seps;
        }
        for child in child_nodes_mut(node) {
            canonical(child);
        }
    }
    for root in &mut expr.nodes {
        canonical(root);
    }
    expr
}

/// The variant names declared by `pub enum MathNode` in `src/ast/mod.rs`:
/// the lines indented one level inside the enum that start with a capital.
fn declared_variants() -> Vec<String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/ast/mod.rs");
    let source = std::fs::read_to_string(path).expect("src/ast/mod.rs is readable");
    let body = source
        .split_once("\npub enum MathNode {\n")
        .expect("src/ast/mod.rs declares `pub enum MathNode`")
        .1;
    let mut variants = Vec::new();
    for line in body.lines() {
        if line == "}" {
            return variants;
        }
        let Some(rest) = line.strip_prefix("    ") else {
            continue;
        };
        if rest.starts_with(|c: char| c.is_ascii_uppercase()) {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            variants.push(name);
        }
    }
    panic!("`pub enum MathNode` in src/ast/mod.rs has no closing brace");
}

/// Every declared variant is either generated or excluded with a reason, and
/// the generator really builds each one it claims.
#[test]
fn generator_covers_every_variant() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config as RunnerConfig, TestRng, TestRunner};
    use std::collections::BTreeSet;

    let declared: BTreeSet<String> = declared_variants().into_iter().collect();
    assert!(
        declared.len() >= 44,
        "parsed only {} MathNode variants: {declared:?}",
        declared.len()
    );
    let named: BTreeSet<String> = NAMED_VARIANTS.iter().map(|s| s.to_string()).collect();
    assert_eq!(
        declared, named,
        "MathNode's variants changed: update variant_name, NAMED_VARIANTS, \
         child_nodes and arb_math_node (or EXCLUDED_VARIANTS)"
    );
    let excluded: BTreeSet<String> = EXCLUDED_VARIANTS
        .iter()
        .map(|(name, reason)| {
            assert!(!reason.is_empty(), "{name} is excluded without a reason");
            assert!(
                declared.contains(*name),
                "{name} is excluded but not declared"
            );
            name.to_string()
        })
        .collect();

    let mut runner = TestRunner::new_with_rng(
        RunnerConfig::default(),
        TestRng::deterministic_rng(proptest::test_runner::RngAlgorithm::ChaCha),
    );
    let strategy = arb_math_node();
    let mut seen = BTreeSet::new();
    for _ in 0..4000 {
        let tree = strategy.new_tree(&mut runner).unwrap().current();
        let mut stack = vec![&tree];
        while let Some(node) = stack.pop() {
            seen.insert(variant_name(node).to_string());
            stack.extend(child_nodes(node));
        }
    }
    for name in &declared {
        if excluded.contains(name) {
            assert!(!seen.contains(name), "{name} is excluded but generated");
        } else {
            assert!(seen.contains(name), "arb_math_node never generated {name}");
        }
    }
}

/// A conservative subset of `MathNode` whose constructs round-trip cleanly
/// through *every* text writer/reader pair. The full `arb_math_node` covers
/// every variant for the "never panics" properties, but several variants are
/// intentionally lossy in one or more formats (e.g. `Rule`, `MathChoice`,
/// `RaiseBox`) and so are excluded from the idempotence properties.
fn arb_roundtrip_node() -> impl Strategy<Value = MathNode> {
    let leaf = prop_oneof![
        arb_number().prop_map(MathNode::Number),
        arb_identifier().prop_map(MathNode::Identifier),
        arb_operator_name()
            .prop_map(|name| MathNode::Operator(OperatorAttr::new(name, LimitStyle::Default))),
        arb_symbol_char().prop_map(|s| MathNode::Symbol(SymbolKind::BinaryOp, s)),
    ];

    leaf.prop_recursive(3, 15, 3, |inner| {
        prop_oneof![
            2 => (arb_fraction_kind(), inner.clone(), inner.clone())
                .prop_map(|(kind, num, den)| MathNode::fraction(kind, num, den)),
            2 => (inner.clone(), inner.clone())
                .prop_map(|(base, sup)| MathNode::superscript(base, sup)),
            2 => (inner.clone(), inner.clone())
                .prop_map(|(base, sub)| MathNode::subscript(base, sub)),
            1 => (inner.clone(), inner.clone(), inner.clone())
                .prop_map(|(base, sub, sup)| MathNode::sub_sup(base, sub, sup)),
            2 => inner.clone().prop_map(|inner| MathNode::Sqrt(Box::new(inner))),
            1 => (inner.clone(), inner.clone())
                .prop_map(|(index, radicand)| MathNode::root(index, radicand)),
            1 => inner.clone().prop_map(|inner| MathNode::fenced("(".to_string(), ")".to_string(), vec![FencedItem::Element(inner)])),
            1 => (arb_nary_op(), arb_limit_style(), inner.clone(), inner.clone(), inner.clone())
                .prop_map(|(op, limits, sub, sup, body)| MathNode::nary(op, Some(sub), Some(sup), body, limits)),
            1 => prop::collection::vec(inner.clone(), 1..=3)
                .prop_map(MathNode::Row),
            // Horizontal braces, operators whose scripts are limits unless
            // `\nolimits` puts them beside.
            1 => (inner.clone(), prop::sample::select(vec![
                ('\u{23B4}', AccentPosition::Above),
                ('\u{23B5}', AccentPosition::Below),
                ('\u{23DE}', AccentPosition::Above),
                ('\u{23DF}', AccentPosition::Below),
            ]))
                .prop_map(|(base, (brace, position))| MathNode::accent(base, brace, position, true)),
            1 => prop::collection::vec(inner.clone(), 1..=2)
                .prop_map(|nodes| MathNode::Styled(TextStyle::Bold, nodes)),
        ]
    })
}

fn arb_roundtrip_expr() -> impl Strategy<Value = MathExpr> {
    prop::collection::vec(arb_roundtrip_node(), 1..=3).prop_map(MathExpr::inline)
}

// =========================================================================
// Conditional properties must check enough cases
// =========================================================================

/// The value of `result`, or a rejection of the case when a step the property
/// needs fails. Proptest then draws another case, and fails the test once a
/// block has rejected more than its `max_global_rejects`, so every property
/// below asserts on exactly its configured number of cases and cannot pass
/// vacuously because, say, the writer refuses every generated tree.
fn needed<T, E>(result: Result<T, E>, step: &'static str) -> Result<T, TestCaseError> {
    result.map_err(|_| TestCaseError::reject(step))
}

/// Rejections allowed in a block whose cases are drawn from
/// [`arb_roundtrip_expr`]. Every writer and reader step succeeds on this
/// subset, so a rejection is a finding in itself.
const MAX_ROUNDTRIP_REJECTS: u32 = 0;

/// Rejections allowed in a block whose cases come from the full
/// [`arb_math_expr`]. No step has refused a generated tree (40 seeds when this
/// was set); raise it, with the reason, only for a refusal that is correct.
const MAX_FULL_AST_REJECTS: u32 = 0;

/// `cases` checked cases, allowing `max_rejects` rejected ones.
fn checked_cases(cases: u32, max_rejects: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        max_global_rejects: max_rejects,
        ..ProptestConfig::default()
    }
}

// =========================================================================
// Property: heap <-> compact conversion is lossless
// =========================================================================

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    /// `to_math_expr ∘ from_math_expr` is the identity on the heap AST,
    /// including the size declarations and line breaks that once collapsed
    /// to an empty row and a zero space. It holds on the canonical form of
    /// the generated tree (see [`compact_canonical`]).
    #[test]
    fn heap_compact_heap_is_identity(expr in arb_math_expr().prop_map(compact_canonical)) {
        let compact = mathema::ast::compact::CompactExpr::from_math_expr(&expr).unwrap();
        prop_assert_eq!(compact.to_math_expr().unwrap(), expr);
    }

    /// `from_math_expr ∘ to_math_expr` is the identity on compact trees the
    /// parser built, not only on ones that came from the heap.
    #[test]
    fn compact_heap_compact_is_identity(input in arb_declaration_latex()) {
        use mathema::ast::compact::CompactExpr;
        let parsed = mathema::from_latex(&input).unwrap();
        let compact = parsed.compact_expr();
        let rebuilt = CompactExpr::from_math_expr(&compact.to_math_expr().unwrap()).unwrap();
        prop_assert_eq!(rebuilt.display, compact.display);
        prop_assert_eq!(dump(&rebuilt), dump(compact), "{}", input);
    }
}

/// The subtree structure of a compact expression, independent of where the
/// arena stores each node.
fn dump(expr: &mathema::CompactExpr) -> String {
    use mathema::ast::arena::AstArena;
    use mathema::ast::compact::{CompactNode, NodeId};
    fn node(arena: &AstArena, id: NodeId, out: &mut String) {
        let mut list = |tag: &str, ids: &[NodeId]| {
            out.push_str(tag);
            out.push('(');
            for &id in ids {
                node(arena, id, out);
                out.push(' ');
            }
            out.push(')');
        };
        match *arena.node(id) {
            CompactNode::Row(span) => list("row", arena.children(span)),
            CompactNode::Styled(style, span) => list(&format!("{style:?}"), arena.children(span)),
            CompactNode::Fraction { num, den, .. } => list("frac", &[num, den]),
            CompactNode::Superscript { base, sup, .. } => list("sup", &[base, sup]),
            CompactNode::Sqrt(inner) => list("sqrt", &[inner]),
            CompactNode::Identifier(s) => out.push_str(arena.str_val(s)),
            leaf @ (CompactNode::SizeScale(_)
            | CompactNode::Newline
            | CompactNode::StyleSwitch(_)) => {
                out.push_str(&format!("{leaf:?}"));
            },
            other => panic!("the generator does not build {other:?}"),
        }
    }
    let mut out = String::new();
    for &id in expr.arena.children(expr.roots) {
        node(&expr.arena, id, &mut out);
        out.push(' ');
    }
    out
}

/// LaTeX whose parse holds size declarations, style switches and line breaks
/// in every kind of list, with source line endings between its items.
fn arb_declaration_latex() -> impl Strategy<Value = String> {
    let leaf = prop_oneof![
        Just("x".to_string()),
        Just("y".to_string()),
        prop::sample::select(vec![
            "tiny",
            "scriptsize",
            "footnotesize",
            "small",
            "normalsize",
            "large",
            "Large",
            "LARGE",
            "huge",
            "Huge",
            "scriptstyle",
        ])
        .prop_map(|name| format!("\\{name} ")),
    ];
    leaf.prop_recursive(4, 32, 4, |inner| {
        // Items are parted by nothing, a space or a line ending, which TeX
        // reads as a space.
        let item = (inner, prop::sample::select(vec!["", " ", "\n", "\r\n"]))
            .prop_map(|(item, separator)| item + separator);
        let list = prop::collection::vec(item, 1..=4).prop_map(|items| items.concat());
        prop_oneof![
            3 => list.clone(),
            2 => list.clone().prop_map(|s| format!("{{{s}}}")),
            1 => (list.clone(), list.clone()).prop_map(|(a, b)| format!("{a}\\\\ {b}")),
            1 => (list.clone(), list.clone()).prop_map(|(a, b)| format!("\\frac{{{a}}}{{{b}}}")),
            1 => list.clone().prop_map(|s| format!("z^{{{s}}}")),
            1 => list.clone().prop_map(|s| format!("\\mathbf{{{s}}}")),
            1 => list.prop_map(|s| format!("\\sqrt{{{s}}}")),
        ]
    })
}

// =========================================================================
// Property: LaTeX write never panics
// =========================================================================

proptest! {
    #![proptest_config(checked_cases(200, MAX_FULL_AST_REJECTS))]

    #[test]
    fn latex_write_never_panics(expr in arb_math_expr()) {
        let config = Config::default();
        let _ = LatexWriter::write(&expr, &config);
    }

    /// Every `^`/`_` the writer emits takes one TeX token or a brace group.
    #[test]
    fn latex_script_arguments_are_one_tex_token(expr in arb_math_expr()) {
        let config = Config::default();
        let latex = needed(LatexWriter::write(&expr, &config), "LaTeX write")?;
        let checked = common::check_script_args(&latex);
        prop_assert!(checked.is_ok(), "{:?}", checked);
    }

    #[test]
    fn mathml_write_never_panics(expr in arb_math_expr()) {
        let config = Config::default();
        let _ = MathmlWriter::write(&expr, &config);
    }

    #[test]
    fn omml_write_never_panics(expr in arb_math_expr()) {
        let config = Config::default();
        let _ = OmmlWriter::write(&expr, &config);
    }

    #[test]
    fn unicode_math_write_never_panics(expr in arb_math_expr()) {
        let config = Config::default();
        let _ = UnicodeMathWriter::write(&expr, &config);
    }
}

// =========================================================================
// Property: LaTeX round-trip is idempotent (write→parse→write = write)
// =========================================================================

proptest! {
    #![proptest_config(checked_cases(100, MAX_ROUNDTRIP_REJECTS))]

    #[test]
    fn latex_roundtrip_idempotent(expr in arb_roundtrip_expr()) {
        let config = Config::default();
        let latex1 = needed(LatexWriter::write(&expr, &config), "LaTeX write")?;
        let parsed = needed(LatexReader::parse(&latex1, &config), "LaTeX read")?;
        let latex2 = needed(LatexWriter::write(&parsed.expr, &config), "LaTeX rewrite")?;
        // Second parse should produce the same output
        let reparsed = LatexReader::parse(&latex2, &config).unwrap();
        let latex3 = LatexWriter::write(&reparsed.expr, &config).unwrap();
        prop_assert_eq!(&latex2, &latex3, "LaTeX not idempotent:\n  first:  {}\n  second: {}", latex2, latex3);
    }

    #[test]
    fn mathml_roundtrip_idempotent(expr in arb_roundtrip_expr()) {
        let config = Config::default();
        let mathml1 = needed(MathmlWriter::write(&expr, &config), "MathML write")?;
        let parsed = needed(MathmlReader::parse(&mathml1, &config), "MathML read")?;
        let mathml2 = needed(MathmlWriter::write(&parsed.expr, &config), "MathML rewrite")?;
        let reparsed = MathmlReader::parse(&mathml2, &config).unwrap();
        let mathml3 = MathmlWriter::write(&reparsed.expr, &config).unwrap();
        prop_assert_eq!(&mathml2, &mathml3, "MathML not idempotent:\n  first:  {}\n  second: {}", mathml2, mathml3);
    }

    /// OMML: write→parse→write must be stable (idempotent), even though OMML
    /// conversion can be lossy for some node kinds.
    #[test]
    fn omml_roundtrip_idempotent(expr in arb_roundtrip_expr()) {
        let config = Config::default();
        let omml1 = needed(OmmlWriter::write(&expr, &config), "OMML write")?;
        let parsed = needed(OmmlReader::parse(&omml1, &config), "OMML read")?;
        let omml2 = needed(OmmlWriter::write(&parsed.expr, &config), "OMML rewrite")?;
        let reparsed = needed(OmmlReader::parse(&omml2, &config), "OMML reread")?;
        let omml3 = OmmlWriter::write(&reparsed.expr, &config).unwrap();
        prop_assert_eq!(&omml2, &omml3, "OMML not idempotent:\n  first:  {}\n  second: {}", omml2, omml3);
    }

    /// MTEF: the writer emits hex, the reader parses it; write→parse→write must
    /// be stable (idempotent) despite MTEF being a lossy target.
    #[test]
    fn mtef_roundtrip_idempotent(expr in arb_roundtrip_expr()) {
        let config = Config::default();
        let mtef1 = needed(MtefWriter::write(&expr, &config), "MTEF write")?;
        let parsed = needed(MtefReader::parse(&mtef1, &config), "MTEF read")?;
        let mtef2 = needed(MtefWriter::write(&parsed.expr, &config), "MTEF rewrite")?;
        let reparsed = needed(MtefReader::parse(&mtef2, &config), "MTEF reread")?;
        let mtef3 = MtefWriter::write(&reparsed.expr, &config).unwrap();
        prop_assert_eq!(&mtef2, &mtef3, "MTEF not idempotent:\n  first:  {}\n  second: {}", mtef2, mtef3);
    }

    /// MTEF writer output must always be readable, in Strict mode too, the
    /// writer must never refuse its own output, and reading must never panic.
    #[test]
    fn mtef_writer_output_reads_in_both_modes(expr in arb_roundtrip_expr()) {
        let config = Config::default();
        let lenient = Config::default().with_strictness(mathema::Strictness::Lenient);
        let written = MtefWriter::write(&expr, &config);
        // The writer refuses output that would not read back; that refusal
        // must never happen (the caller's own limits may still apply).
        prop_assert!(
            !matches!(written, Err(mathema::Error::MtefWrite { .. })),
            "writer output does not read back: {written:?}"
        );
        let hex = needed(written, "MTEF write")?;
        let parsed = MtefReader::parse(&hex, &lenient);
        prop_assert!(parsed.is_ok(), "lenient read failed: {parsed:?}\n  mtef: {hex}");
        let strict = MtefReader::parse(&hex, &config);
        prop_assert!(strict.is_ok(), "strict read failed: {strict:?}\n  mtef: {hex}");
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let _ = mathema::from_mtef_bytes_with(&bytes, &lenient);
        let _ = mathema::from_mtef_bytes(&bytes);
    }

    // NOTE: there is intentionally no `unicode_math_roundtrip_idempotent` here.
    // UnicodeMath is a *linear* notation and the writer does not fully
    // parenthesize fraction/script operands, so siblings like `a^b/c` are
    // genuinely ambiguous and the format is not write→parse→write idempotent
    // (confirmed empirically by proptest). This matches the assessment, which
    // classifies UnicodeMath write support as lossy. `unicode_math_write_never_panics`
    // still exercises every AST variant, and `reader::unicode_math` unit
    // tests cover specific parse behaviors (incl. parenthesized-argument absorption).
}

// =========================================================================
// Property: cross-format doesn't panic (LaTeX → X → LaTeX)
// =========================================================================

proptest! {
    #![proptest_config(checked_cases(100, MAX_FULL_AST_REJECTS))]

    #[test]
    fn cross_format_latex_mathml_no_panic(expr in arb_math_expr()) {
        let config = Config::default();
        let latex = needed(LatexWriter::write(&expr, &config), "LaTeX write")?;
        let parsed = needed(LatexReader::parse(&latex, &config), "LaTeX read")?;
        let _ = MathmlWriter::write(&parsed.expr, &config);
    }

    #[test]
    fn cross_format_latex_omml_no_panic(expr in arb_math_expr()) {
        let config = Config::default();
        let latex = needed(LatexWriter::write(&expr, &config), "LaTeX write")?;
        let parsed = needed(LatexReader::parse(&latex, &config), "LaTeX read")?;
        let _ = OmmlWriter::write(&parsed.expr, &config);
    }

    #[test]
    fn cross_format_latex_unicode_no_panic(expr in arb_math_expr()) {
        let config = Config::default();
        let latex = needed(LatexWriter::write(&expr, &config), "LaTeX write")?;
        let parsed = needed(LatexReader::parse(&latex, &config), "LaTeX read")?;
        let _ = UnicodeMathWriter::write(&parsed.expr, &config);
    }
}

// =========================================================================
// Property: generated LaTeX strings parse without panic
// =========================================================================

fn arb_latex_fragment() -> impl Strategy<Value = String> {
    prop_oneof![
        // Simple expressions
        Just("x".to_string()),
        Just("x^2".to_string()),
        Just("x_i".to_string()),
        Just("x_i^2".to_string()),
        Just("\\frac{a}{b}".to_string()),
        Just("\\sqrt{x}".to_string()),
        Just("\\sqrt[3]{x}".to_string()),
        // Composed expressions
        (arb_identifier(), arb_number()).prop_map(|(id, num)| format!("{id}^{{{num}}}")),
        (arb_identifier(), arb_number()).prop_map(|(id, num)| format!("{id}_{{{num}}}")),
        (arb_number(), arb_number()).prop_map(|(a, b)| format!("\\frac{{{a}}}{{{b}}}")),
        (arb_identifier(),).prop_map(|(id,)| format!("\\sqrt{{{id}}}")),
        // Nested
        (arb_number(), arb_number(), arb_number(), arb_number()).prop_map(|(a, b, c, d)| format!(
            "\\frac{{\\frac{{{a}}}{{{b}}}}}{{\\frac{{{c}}}{{{d}}}}}"
        )),
    ]
}

proptest! {
    #![proptest_config(checked_cases(200, 0))]

    #[test]
    fn latex_parse_never_panics(input in arb_latex_fragment()) {
        let config = Config::default();
        let _ = LatexReader::parse(&input, &config);
    }

    #[test]
    fn latex_fragment_roundtrip(input in arb_latex_fragment()) {
        let config = Config::default();
        // Every fragment is valid LaTeX, so none may be rejected.
        let parsed = needed(LatexReader::parse(&input, &config), "LaTeX read")?;
        let output = LatexWriter::write(&parsed.expr, &config).unwrap();
        let reparsed = LatexReader::parse(&output, &config).unwrap();
        prop_assert_eq!(&parsed.expr, &reparsed.expr,
            "Round-trip failed: {} → {}", input, output);
    }
}
