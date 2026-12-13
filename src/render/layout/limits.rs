use super::*;

use crate::unicode::symbols::is_integral_operator;

/// Check whether a MathNode is a large (n-ary) operator symbol.
pub(super) fn is_large_op(node: &MathNode) -> bool {
    matches!(node, MathNode::Symbol(SymbolKind::LargeOp, _))
}

/// MathML lets a singleton row stand in for its core operator when deciding
/// whether under/over limits move to the side in compact styles.
pub(super) fn inline_limit_base(
    mut base: &MathNode,
    movable: bool,
    style: MathStyle,
) -> Option<&MathNode> {
    if !movable || style.is_display() {
        return None;
    }
    while let MathNode::Row(nodes) = base {
        let [child] = nodes.as_slice() else {
            return None;
        };
        base = child;
    }
    let mut core = base;
    loop {
        match core {
            MathNode::Color { content, .. } => core = content,
            MathNode::Row(nodes) => {
                let [child] = nodes.as_slice() else { break };
                core = child;
            },
            _ => break,
        }
    }
    matches!(
        core,
        MathNode::Symbol(SymbolKind::LargeOp, _)
            | MathNode::Operator(OperatorAttr {
                limit_style: LimitStyle::Default,
                ..
            })
            | MathNode::StructuredOperator {
                form: OperatorNameForm::Starred(LimitStyle::Default),
                ..
            }
            | MathNode::MathAtom {
                atom_type: MathAtomType::Op,
                ..
            }
    )
    .then_some(base)
}

pub(super) fn inline_limit_base_c(
    ast: &AstArena,
    mut base: NodeId,
    movable: bool,
    style: MathStyle,
) -> Option<NodeId> {
    if !movable || style.is_display() {
        return None;
    }
    while let CompactNode::Row(span) = *ast.node(base) {
        let &[child] = ast.children(span) else {
            return None;
        };
        base = child;
    }
    matches!(
        *ast.node(ast.operator_core(base)),
        CompactNode::Symbol(SymbolKind::LargeOp, _)
            | CompactNode::Operator {
                limits: LimitStyle::Default,
                ..
            }
            | CompactNode::StructuredOperator {
                form: OperatorNameForm::Starred(LimitStyle::Default),
                ..
            }
            | CompactNode::MathAtom {
                atom_type: MathAtomType::Op,
                ..
            }
    )
    .then_some(base)
}

/// Check whether a MathNode wants above/below limits in the given style.
/// Returns true for: Symbol(LargeOp) in display mode, Operator with AboveBelow limits,
/// or Operator with Default limits in display mode.
pub(super) fn wants_limits_above_below(node: &MathNode, style: MathStyle) -> bool {
    match node {
        MathNode::Symbol(SymbolKind::LargeOp, s) => {
            style.is_display() && !s.chars().next().is_some_and(is_integral_operator)
        },
        MathNode::Operator(OperatorAttr { limit_style, .. }) => match limit_style {
            LimitStyle::AboveBelow => true,
            LimitStyle::Default => style.is_display(),
            LimitStyle::SubSup => false,
        },
        MathNode::StructuredOperator { form, .. } => match form.limit_style() {
            LimitStyle::AboveBelow => true,
            LimitStyle::Default => style.is_display(),
            LimitStyle::SubSup => false,
        },
        // Decorated compounds fall through as ordinary bases; variable-limit
        // macros add an explicit movable MathAtom when outer scripts move.
        _ => false,
    }
}

/// Check whether a CompactNode is a large (n-ary) operator symbol.
pub(super) fn is_large_op_c(arena: &AstArena, id: NodeId) -> bool {
    matches!(arena.node(id), CompactNode::Symbol(SymbolKind::LargeOp, _))
}

/// Extract the first character from a large-op symbol node.
pub(super) fn large_op_char(node: &MathNode) -> Option<char> {
    match node {
        MathNode::Symbol(SymbolKind::LargeOp, s) => s.chars().next(),
        _ => None,
    }
}

/// Extract the first character from a large-op compact symbol node.
pub(super) fn large_op_char_c(arena: &AstArena, id: NodeId) -> Option<char> {
    match arena.node(id) {
        CompactNode::Symbol(SymbolKind::LargeOp, sid) => arena.str_val(*sid).chars().next(),
        _ => None,
    }
}

/// Check whether a compact node wants above/below limits in the given style.
/// Returns true for: Symbol(LargeOp) in display mode, Operator with AboveBelow limits,
/// or Operator with Default limits in display mode.
pub(super) fn wants_limits_above_below_c(arena: &AstArena, id: NodeId, style: MathStyle) -> bool {
    match *arena.node(id) {
        CompactNode::Symbol(SymbolKind::LargeOp, sid) => {
            style.is_display()
                && !arena
                    .str_val(sid)
                    .chars()
                    .next()
                    .is_some_and(is_integral_operator)
        },
        CompactNode::Operator { limits, .. } => match limits {
            LimitStyle::AboveBelow => true,
            LimitStyle::Default => style.is_display(),
            LimitStyle::SubSup => false,
        },
        CompactNode::StructuredOperator { form, .. } => match form.limit_style() {
            LimitStyle::AboveBelow => true,
            LimitStyle::Default => style.is_display(),
            LimitStyle::SubSup => false,
        },
        // Decorated compounds fall through as ordinary bases; variable-limit
        // macros add an explicit movable MathAtom when outer scripts move.
        _ => false,
    }
}

/// The canonical stretchy over/under symbol for `sym`, accepting the
/// vertical-presentation-form braces (`︷` U+FE37, `︸` U+FE38) that MathML
/// sources use for `⏞`/`⏟` (the font has no glyph for the former).
pub(in crate::render) use crate::ast::atoms::canonical_stretchy_overunder;

/// Layout a big operator (LargeOp symbol) with limits above/below (heap path).
/// Used when SubSup/Subscript/Superscript has a large-op base in display mode.
pub(super) fn layout_big_op_limits_heap(
    base: &MathNode,
    sub: Option<&MathNode>,
    sup: Option<&MathNode>,
    ctx: &LayoutCtx,
) -> LayoutBox {
    let p = &ctx.params;
    let size = ctx.size();

    // Build the operator glyph at display size
    let op_ch = large_op_char(base).unwrap_or('\u{2211}');
    let op_size = size * metrics::display_op_scale(op_ch);
    let m = metrics::glyph_metrics_display(op_ch);
    let op_box = LayoutBox::glyph_with_metrics(op_ch, m, op_size, display_font(op_ch));

    let mut children = Vec::new();
    let mut total_h = op_box.height;
    let mut total_d = op_box.depth;
    let mut max_w = op_box.width;

    let sup_box = sup.map(|s| {
        let sup_ctx = ctx.with_style(ctx.style.sup());
        layout_node(s, &sup_ctx)
    });
    let sub_box = sub.map(|s| {
        let sub_ctx = ctx.with_style(ctx.style.sub());
        layout_node(s, &sub_ctx)
    });

    // KaTeX assembleSupSub: gap = max(bigOpSpacing1, bigOpSpacing3 - sup.depth)
    let sup_gap = sup_box.as_ref().map_or(0.0, |sb| {
        (p.big_op_spacing[0] * size).max(p.big_op_spacing[2] * size - sb.depth)
    });
    // KaTeX assembleSupSub: gap = max(bigOpSpacing2, bigOpSpacing4 - sub.height)
    let sub_gap = sub_box.as_ref().map_or(0.0, |sb| {
        (p.big_op_spacing[1] * size).max(p.big_op_spacing[3] * size - sb.height)
    });
    let padding = p.big_op_spacing[4] * size;

    if let Some(ref sb) = sup_box {
        max_w = max_w.max(sb.width);
        total_h += sb.height + sb.depth + sup_gap + padding;
    }
    if let Some(ref sb) = sub_box {
        max_w = max_w.max(sb.width);
        total_d += sb.height + sb.depth + sub_gap + padding;
    }

    // Center op horizontally
    let op_dx = (max_w - op_box.width) / 2.0;

    if let Some(sb) = sup_box {
        let sup_dx = (max_w - sb.width) / 2.0;
        let sup_dy = op_box.height + sup_gap + sb.depth;
        children.push(PositionedBox::new(sup_dx, sup_dy, sb));
    }
    let op_depth = op_box.depth;
    children.push(PositionedBox::new(op_dx, 0.0, op_box));
    if let Some(sb) = sub_box {
        let sub_dx = (max_w - sb.width) / 2.0;
        let sub_dy = -(op_depth + sub_gap + sb.height);
        children.push(PositionedBox::new(sub_dx, sub_dy, sb));
    }

    LayoutBox {
        width: max_w,
        height: total_h,
        depth: total_d,
        kind: BoxKind::HBox { children },
    }
}

/// Layout a named operator (e.g. \lim, \min, \max) with limits above/below (heap path).
/// Unlike `layout_big_op_limits_heap`, this does not apply large-op glyph scaling —
/// the operator is rendered as normal text with limits centered above/below.
pub(super) fn layout_op_limits_above_below_heap(
    base: &MathNode,
    sub: Option<&MathNode>,
    sup: Option<&MathNode>,
    ctx: &LayoutCtx,
) -> LayoutBox {
    let p = &ctx.params;
    let size = ctx.size();

    // Layout the operator base normally (e.g. "lim" as text)
    let op_box = layout_node(base, ctx);

    let mut children = Vec::new();
    let mut total_h = op_box.height;
    let mut total_d = op_box.depth;
    let mut max_w = op_box.width;

    let sup_box = sup.map(|s| {
        let sup_ctx = ctx.with_style(ctx.style.sup());
        layout_node(s, &sup_ctx)
    });
    let sub_box = sub.map(|s| {
        let sub_ctx = ctx.with_style(ctx.style.sub());
        layout_node(s, &sub_ctx)
    });

    // KaTeX assembleSupSub: gap = max(bigOpSpacing1, bigOpSpacing3 - sup.depth)
    let sup_gap = sup_box.as_ref().map_or(0.0, |sb| {
        (p.big_op_spacing[0] * size).max(p.big_op_spacing[2] * size - sb.depth)
    });
    // KaTeX assembleSupSub: gap = max(bigOpSpacing2, bigOpSpacing4 - sub.height)
    let sub_gap = sub_box.as_ref().map_or(0.0, |sb| {
        (p.big_op_spacing[1] * size).max(p.big_op_spacing[3] * size - sb.height)
    });
    let padding = p.big_op_spacing[4] * size;

    if let Some(ref sb) = sup_box {
        max_w = max_w.max(sb.width);
        total_h += sb.height + sb.depth + sup_gap + padding;
    }
    if let Some(ref sb) = sub_box {
        max_w = max_w.max(sb.width);
        total_d += sb.height + sb.depth + sub_gap + padding;
    }

    let op_dx = (max_w - op_box.width) / 2.0;

    if let Some(sb) = sup_box {
        let sup_dx = (max_w - sb.width) / 2.0;
        let sup_dy = op_box.height + sup_gap + sb.depth;
        children.push(PositionedBox::new(sup_dx, sup_dy, sb));
    }
    let op_depth = op_box.depth;
    children.push(PositionedBox::new(op_dx, 0.0, op_box));
    if let Some(sb) = sub_box {
        let sub_dx = (max_w - sb.width) / 2.0;
        let sub_dy = -(op_depth + sub_gap + sb.height);
        children.push(PositionedBox::new(sub_dx, sub_dy, sb));
    }

    LayoutBox {
        width: max_w,
        height: total_h,
        depth: total_d,
        kind: BoxKind::HBox { children },
    }
}

/// The sign and placement of an n-ary node or of a stack on a bare sign.
pub(super) struct NaryOp<'a> {
    op: char,
    color: Option<&'a str>,
    limits: LimitStyle,
    movable: bool,
}

impl NaryOp<'_> {
    pub(super) fn plain(op: char, limits: LimitStyle) -> Self {
        Self {
            op,
            color: None,
            limits,
            movable: false,
        }
    }

    fn sign(&self, style: MathStyle, size: f64, scale: f64) -> OperatorSign {
        let mut sign = OperatorSign::new(self.op, style, size, scale);
        // The text-style subscript of \ointop starts at cmex10's
        // uncorrected advance, 17/36 em. Keep the drawn glyph's full
        // advance for a superscript, as for the other large operators.
        if self.movable
            && self.op == '∮'
            && matches!(style, MathStyle::Text | MathStyle::TextCramped)
        {
            sign.metrics.italic = sign.metrics.advance() - 17.0 / 36.0;
            sign.metrics.width = 17.0 / 36.0;
        }
        sign
    }
}

/// A painted large operator uses the same glyph metrics and limit placement
/// as an n-ary node. The colour applies to its sign only. So does a sign
/// whose limits move to its side in this style: TeX sets an operator's
/// scripts beside it as those of the box it makes of the sign, as it sets
/// an n-ary node's (`\textstyle\intop_a^b` is `\textstyle\int_a^b`).
pub(super) fn painted_nary(base: &MathNode, movable: bool, style: MathStyle) -> Option<NaryOp<'_>> {
    let mut base = base;
    // Its limits move to the side of the sign in a singleton row too, as
    // `inline_limit_base` takes it.
    while movable
        && !style.is_display()
        && let MathNode::Row(nodes) = base
        && let [child] = nodes.as_slice()
    {
        base = child;
    }
    match base {
        MathNode::Color { color, content } => {
            let MathNode::Symbol(SymbolKind::LargeOp, text) = &**content else {
                return None;
            };
            painted_nary_sign(text, Some(color), movable, style)
        },
        // The portable LaTeX spelling for \ointop is \mathop{\oint}.
        // Its bare sign is an operandless n-ary node after a LaTeX pass
        // and a symbol after a MathML pass. A compound stays a box.
        MathNode::MathAtom {
            atom_type: MathAtomType::Op,
            content,
        } if movable && !style.is_display() => {
            match &**content {
                MathNode::Symbol(SymbolKind::LargeOp, text) if text == "∮" => {},
                MathNode::Nary {
                    op: '∮',
                    sub: None,
                    sup: None,
                    body,
                    limits: LimitStyle::Default,
                } if matches!(&**body, MathNode::Row(row) if row.is_empty()) => {},
                _ => return None,
            }
            painted_nary_sign("∮", None, movable, style)
        },
        MathNode::Symbol(SymbolKind::LargeOp, text) if movable && !style.is_display() => {
            painted_nary_sign(text, None, movable, style)
        },
        _ => None,
    }
}

pub(super) fn painted_nary_c(
    ast: &AstArena,
    base: NodeId,
    movable: bool,
    style: MathStyle,
) -> Option<NaryOp<'_>> {
    let mut base = base;
    while movable
        && !style.is_display()
        && ast.attrs(base).is_none()
        && let CompactNode::Row(span) = *ast.node(base)
        && let &[child] = ast.children(span)
    {
        base = child;
    }
    if ast.attrs(base).is_some() {
        return None;
    }
    match *ast.node(base) {
        CompactNode::Color { color, content } => {
            if ast.attrs(content).is_some() {
                return None;
            }
            let CompactNode::Symbol(SymbolKind::LargeOp, text) = *ast.node(content) else {
                return None;
            };
            painted_nary_sign(ast.str_val(text), Some(ast.str_val(color)), movable, style)
        },
        CompactNode::MathAtom {
            atom_type: MathAtomType::Op,
            content,
        } if movable && !style.is_display() && ast.attrs(content).is_none() => {
            match *ast.node(content) {
                CompactNode::Symbol(SymbolKind::LargeOp, text) if ast.str_val(text) == "∮" => {},
                CompactNode::Nary {
                    op: '∮',
                    sub,
                    sup,
                    body,
                    limits: LimitStyle::Default,
                } if sub.is_none()
                    && sup.is_none()
                    && (body.is_none()
                        || ast.attrs(body).is_none()
                            && matches!(*ast.node(body), CompactNode::Row(row) if row.is_empty())) =>
                    {},
                _ => return None,
            }
            painted_nary_sign("∮", None, movable, style)
        },
        CompactNode::Symbol(SymbolKind::LargeOp, text) if movable && !style.is_display() => {
            painted_nary_sign(ast.str_val(text), None, movable, style)
        },
        _ => None,
    }
}

fn painted_nary_sign<'a>(
    text: &str,
    color: Option<&'a str>,
    movable: bool,
    style: MathStyle,
) -> Option<NaryOp<'a>> {
    let op = text.chars().next()?;
    if text.len() != op.len_utf8() {
        return None;
    }
    // amsmath puts the two signs in a single \mathop for \displaylimits.
    // The side script then follows the whole box, with no italic correction.
    if movable && op == '∬' {
        return None;
    }
    let limits = if !movable {
        LimitStyle::AboveBelow
    } else if !style.is_display() {
        LimitStyle::SubSup
    } else if is_integral_operator(op) {
        // An explicitly movable integral uses the generic under/over layout.
        return None;
    } else {
        LimitStyle::Default
    };
    Some(NaryOp {
        op,
        color,
        limits,
        movable,
    })
}

pub(super) fn layout_nary(
    spec: NaryOp<'_>,
    sub: Option<&MathNode>,
    sup: Option<&MathNode>,
    body: &MathNode,
    ctx: &LayoutCtx,
) -> LayoutBox {
    // The operator is set first, then its body, then the two are put
    // together: only this frame is on the stack while the body is laid out.
    let operator = nary_operator(&spec, body, ctx);
    let body_box = layout_node(body, ctx);
    nary_with_body(spec.op, sub, sup, spec.limits, ctx, operator, body_box)
}

/// A large operator laid out before its body: the glyph, centered on the
/// axis by `axis_delta`, at `op_size`, its italic correction `op_ic`, and the
/// space after it.
struct NaryOperator {
    op_box: LayoutBox,
    op_size: f64,
    op_ic: f64,
    axis_delta: f64,
    thin_space: f64,
}

/// The sign of an operator, shared by n-ary nodes and bare MathML signs.
pub(super) struct OperatorSign {
    ch: char,
    size: f64,
    metrics: GlyphMetrics,
    font: FontId,
    repeat_kern: Option<f64>,
}

impl OperatorSign {
    pub(super) fn new(op: char, style: MathStyle, size: f64, scale: f64) -> Self {
        let ch = if op == '∬' { '∫' } else { op };
        let (factor, mut metrics, font) = if style.is_display() {
            (
                metrics::display_op_scale(ch),
                metrics::glyph_metrics_display(ch),
                display_font(ch),
            )
        } else {
            (1.0, metrics::glyph_metrics(ch), FontId::Math)
        };
        // amsmath's \iint is two \intop signs. Their 3mu Op-Op glue
        // combines with \intkern@ (-6mu, another -3mu in display).
        // Use the advances and italic corrections of cmex10 and cmex7
        // for the pair, keeping the height and depth of the drawn glyph.
        let repeat_kern = (op == '∬').then(|| {
            let (advance, italic) = style.choose(
                (1.0, 4.0 / 9.0),
                (2.0 / 3.0, 7.0 / 36.0),
                (0.769845, 0.21528),
                (0.769845, 0.21528),
            );
            metrics.width = (advance - italic) / factor;
            metrics.italic = italic / factor;
            let quad = TexParams::for_size_class(style.size_class()).quad;
            let mu = if style.is_display() { -6.0 } else { -3.0 };
            mu / 18.0 * quad * size * scale
        });
        Self {
            ch,
            size: size * factor * scale,
            metrics,
            font,
            repeat_kern,
        }
    }

    pub(super) fn layout(&self) -> LayoutBox {
        let glyph = LayoutBox::glyph_with_metrics(self.ch, self.metrics, self.size, self.font);
        let Some(kern) = self.repeat_kern else {
            return glyph;
        };
        let dx = glyph.width + kern;
        LayoutBox {
            width: dx + glyph.width,
            height: glyph.height,
            depth: glyph.depth,
            kind: BoxKind::HBox {
                children: vec![
                    PositionedBox::at_origin(glyph.clone()),
                    PositionedBox::new(dx, 0.0, glyph),
                ],
            },
        }
    }

    pub(super) fn layout_arena(&self, arena: &mut LayoutArena) -> LayoutBoxId {
        let glyph = alloc_glyph_with_metrics(arena, self.ch, self.metrics, self.size, self.font);
        match self.repeat_kern {
            Some(kern) => build_hbox_arena(glyph, glyph, kern, arena),
            None => glyph,
        }
    }
}

/// The operator of [`layout_nary`].
fn nary_operator(spec: &NaryOp<'_>, body: &MathNode, ctx: &LayoutCtx) -> NaryOperator {
    let NaryOp { op, color, .. } = *spec;
    let p = &ctx.params;
    let size = ctx.size();
    // The space between the operator and its operand.
    let thin_space = spacing::nary_body_atom(body, ctx.branch_style()).map_or(0.0, |atom| {
        spacing::inter_atom_space(AtomType::Op, atom, ctx.branch_style()) * size
    });

    let sign = spec.sign(ctx.branch_style(), size, 1.0);
    let op_size = sign.size;
    let op_box = sign.layout();
    let op_box = match color {
        Some(color) => op_box.with_color(color),
        None => op_box,
    };

    // TeX: center the large operator on the math axis.
    // delta = axis_height - (height - depth) / 2
    let axis_delta = if ctx.branch_style().is_display() || metrics::is_integral(op) {
        p.axis_height * size - (op_box.height - op_box.depth) / 2.0
    } else {
        0.0
    };

    // Italic correction of the operator glyph (lost once it is wrapped in an
    // HBox), used to offset side-set scripts diagonally (e.g. integral limits).
    let op_ic = sign.metrics.italic * op_size;
    NaryOperator {
        op_box,
        op_size,
        op_ic,
        axis_delta,
        thin_space,
    }
}

/// The operator of [`layout_nary`] with its limits and laid-out body.
fn nary_with_body(
    op: char,
    sub: Option<&MathNode>,
    sup: Option<&MathNode>,
    limits: LimitStyle,
    ctx: &LayoutCtx,
    operator: NaryOperator,
    body_box: LayoutBox,
) -> LayoutBox {
    let NaryOperator {
        op_box,
        op_size,
        op_ic,
        axis_delta,
        thin_space,
    } = operator;
    let p = &ctx.params;
    let size = ctx.size();
    // Capture body dimensions before any move
    let body_w = body_box.width;
    let body_h = body_box.height;
    let body_d = body_box.depth;

    let use_limits = match limits {
        LimitStyle::AboveBelow => true,
        LimitStyle::SubSup => false,
        // Integrals default to side-limits (nolimits); sums/products to above/below in display.
        LimitStyle::Default => ctx.branch_style().is_display() && !is_integral_operator(op),
    };

    if use_limits {
        // Limits above/below
        let mut children = Vec::new();
        // Account for axis centering shift in effective op dimensions
        let eff_op_h = op_box.height + axis_delta;
        let eff_op_d = (op_box.depth - axis_delta).max(0.0);
        let mut total_h = eff_op_h;
        let mut total_d = eff_op_d;
        let mut max_w = op_box.width;

        let sup_box = sup.map(|s| {
            let sup_ctx = ctx.with_style(ctx.style.sup());
            layout_node(s, &sup_ctx)
        });
        let sub_box = sub.map(|s| {
            let sub_ctx = ctx.with_style(ctx.style.sub());
            layout_node(s, &sub_ctx)
        });

        // KaTeX assembleSupSub: gap = max(bigOpSpacing1, bigOpSpacing3 - sup.depth)
        let sup_gap = sup_box.as_ref().map_or(0.0, |sb| {
            (p.big_op_spacing[0] * size).max(p.big_op_spacing[2] * size - sb.depth)
        });
        // KaTeX assembleSupSub: gap = max(bigOpSpacing2, bigOpSpacing4 - sub.height)
        let sub_gap = sub_box.as_ref().map_or(0.0, |sb| {
            (p.big_op_spacing[1] * size).max(p.big_op_spacing[3] * size - sb.height)
        });
        let padding = p.big_op_spacing[4] * size;

        if let Some(ref sb) = sup_box {
            max_w = max_w.max(sb.width);
            total_h += sb.height + sb.depth + sup_gap + padding;
        }
        if let Some(ref sb) = sub_box {
            max_w = max_w.max(sb.width);
            total_d += sb.height + sb.depth + sub_gap + padding;
        }

        // Center op
        let op_dx = (max_w - op_box.width) / 2.0;

        if let Some(sb) = sup_box {
            // Center over the op; for a slanted operator (integral) nudge toward
            // the glyph's top by half its italic correction.
            let sup_dx = (max_w - sb.width) / 2.0 + op_ic / 2.0;
            let sup_dy = eff_op_h + sup_gap + sb.depth;
            children.push(PositionedBox::new(sup_dx, sup_dy, sb));
        }
        children.push(PositionedBox::new(op_dx, axis_delta, op_box));
        if let Some(sb) = sub_box {
            let sub_dx = (max_w - sb.width) / 2.0 - op_ic / 2.0;
            let sub_dy = -(eff_op_d + sub_gap + sb.height);
            children.push(PositionedBox::new(sub_dx, sub_dy, sb));
        }

        // Body follows
        let nary_width = max_w;
        children.push(PositionedBox::new(nary_width + thin_space, 0.0, body_box));
        LayoutBox {
            width: nary_width + thin_space + body_w,
            height: total_h.max(body_h),
            depth: total_d.max(body_d),
            kind: BoxKind::HBox { children },
        }
    } else {
        // As sub/superscripts — use the already-scaled op_box

        // Wrap large-op glyph in HBox so is_char_box returns false in subsup layout.
        // KaTeX does not treat large operator symbols as character boxes, allowing
        // the sup_drop term (base.height - supDrop) to position scripts proportionally.
        // Apply axis_delta to center the operator on the math axis (TeX Rule 13a/13b).
        let op_box = {
            let w = op_box.width;
            let (h, d) =
                side_script_frame(op, ctx.branch_style(), op_size, op_box.height, op_box.depth);
            let (h, d) = if sub.is_some() || sup.is_some() {
                (h, d)
            } else {
                (op_box.height, op_box.depth)
            };
            let h = h + axis_delta;
            let d = (d - axis_delta).max(0.0);
            LayoutBox {
                width: w,
                height: h,
                depth: d,
                kind: BoxKind::HBox {
                    children: vec![PositionedBox::new(0.0, axis_delta, op_box)],
                },
            }
        };

        let build_hbox = |result: LayoutBox, body_box: LayoutBox| -> LayoutBox {
            let rw = result.width;
            let rh = result.height;
            let rd = result.depth;
            let bw = body_box.width;
            let bh = body_box.height;
            let bd = body_box.depth;
            let children = vec![
                PositionedBox::at_origin(result),
                PositionedBox::new(rw + thin_space, 0.0, body_box),
            ];
            LayoutBox {
                width: rw + thin_space + bw,
                height: rh.max(bh),
                depth: rd.max(bd),
                kind: BoxKind::HBox { children },
            }
        };

        if let (Some(sub_n), Some(sup_n)) = (sub, sup) {
            let result = layout_subsup_from_box_heap(op_box, op_ic, sub_n, sup_n, ctx);
            return build_hbox(result, body_box);
        } else if let Some(sub_n) = sub {
            let result = layout_subscript_from_box_heap(op_box, op_ic, sub_n, ctx);
            return build_hbox(result, body_box);
        } else if let Some(sup_n) = sup {
            let result = layout_superscript_from_box_heap(op_box, sup_n, ctx);
            return build_hbox(result, body_box);
        }

        // Just op + body
        let op_w = op_box.width;
        let op_h = op_box.height;
        let op_d = op_box.depth;
        let children = vec![
            PositionedBox::at_origin(op_box),
            PositionedBox::new(op_w + thin_space, 0.0, body_box),
        ];
        LayoutBox {
            width: op_w + thin_space + body_w,
            height: op_h.max(body_h),
            depth: op_d.max(body_d),
            kind: BoxKind::HBox { children },
        }
    }
}

/// The height and depth of a large operator that its side scripts are placed
/// against.
fn side_script_frame(op: char, style: MathStyle, size: f64, height: f64, depth: f64) -> (f64, f64) {
    match metrics::display_script_frame(op).filter(|_| style.is_display()) {
        Some((h, d)) => (height.max(h * size), depth.max(d * size)),
        None => (height, depth),
    }
}

/// Extract the symbol string from a MathNode if it is a stretchy overunder decoration.
pub(super) fn get_stretchy_overunder_sym(node: &MathNode) -> Option<&'static str> {
    if let MathNode::Symbol(_, s) = node {
        return canonical_stretchy_overunder(s);
    }
    None
}

/// Create a stretchy overunder decoration LayoutBox at the given width.
/// Quantize a stretchy-delimiter target height to a fine (1e-9 em) grid. The
/// heap and arena layout engines accumulate content height in different f64
/// orders, so their raw target heights can differ by ~1 ULP; without this, that
/// sub-ULP difference can straddle a rounding boundary and flip a 4-decimal
/// coordinate in the emitted delimiter path. The adjustment is ≤5e-10 em — far
/// below output precision — so it changes no visible or emitted geometry while
/// keeping the two engines byte-identical.
pub(super) fn quantize_delim_height(h: f64) -> f64 {
    (h * 1.0e9).round() / 1.0e9
}

/// LaTeX's \downbracefill and \upbracefill each use four 0.45em
/// pieces in a fresh text-style formula, even in a script or over an empty
/// group. The leaders between them stretch to fit a wider base.
fn decoration_size(sym: &str, base: f64, size: f64, text_size: f64) -> (f64, f64) {
    let (minimum, height) = match sym {
        "⏞" | "⏟" => (1.8 * text_size, 0.548 * size),
        "⎴" | "⎵" => (0.5 * size, 0.44 * size),
        "‾" => (0.5 * size, 0.08 * size),
        _ => (0.5 * size, 0.40 * size),
    };
    (base.max(minimum), height)
}

pub(super) fn make_stretchy_overunder_box(sym: &str, base: f64, ctx: &LayoutCtx) -> LayoutBox {
    let (width, height) = decoration_size(sym, base, ctx.size(), ctx.text_size());
    LayoutBox {
        width,
        height,
        depth: 0.0,
        kind: BoxKind::SvgPath(stretchy_overunder_path(sym, width, height)),
    }
}

pub(super) fn make_stretchy_overunder_arena(
    sym: &str,
    base: f64,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    let (width, height) = decoration_size(sym, base, ctx.size(), ctx.text_size());
    arena.alloc(ArenaLayoutBox {
        width,
        height,
        depth: 0.0,
        kind: ArenaBoxKind::SvgPath(stretchy_overunder_path(sym, width, height)),
    })
}

/// The gap below a label above something and the space above it (Rule 13a).
fn label_above(p: &TexParams, size: f64, depth: f64) -> (f64, f64) {
    let [above, _, above_baseline, _, outside] = p.big_op_spacing;
    let gap = (above * size).max(above_baseline * size - depth);
    (gap, outside * size)
}

/// The gap above a label below something and the space below it (Rule 13a).
fn label_below(p: &TexParams, size: f64, height: f64) -> (f64, f64) {
    let [_, below, _, below_baseline, outside] = p.big_op_spacing;
    let gap = (below * size).max(below_baseline * size - height);
    (gap, outside * size)
}

pub(super) fn layout_overscript(base: &MathNode, over: &MathNode, ctx: &LayoutCtx) -> LayoutBox {
    let p = &ctx.params;
    let size = ctx.size();

    // An extensible arrow with a label that does not fit on the glyph.
    let mut label = None;
    if let Some(arrow_ch) = get_extensible_arrow_heap(base) {
        let over_ctx = ctx.with_style(ctx.style.sup());
        let over_box = layout_node(over, &over_ctx);
        if let Some(arrow_w) = extensible_arrow_width(arrow_ch, over_box.width, size) {
            let arrow_box =
                make_extensible_arrow_box(arrow_ch, arrow_w, size, p.axis_height * size);
            let arrow_d = arrow_box.depth;

            let (gap, pad) = label_above(p, size, over_box.depth);
            let max_w = arrow_box.width.max(over_box.width);
            let base_dx = (max_w - arrow_box.width) / 2.0;
            let over_dx = (max_w - over_box.width) / 2.0;
            let over_dy = arrow_box.height + gap + over_box.depth;
            let over_h = over_box.height;

            let children = vec![
                PositionedBox::new(base_dx, 0.0, arrow_box),
                PositionedBox::new(over_dx, over_dy, over_box),
            ];

            return LayoutBox {
                width: max_w,
                height: over_dy + over_h + pad,
                depth: arrow_d,
                kind: BoxKind::VBox { children },
            };
        }
        label = Some(over_box);
    }

    let base_box = layout_node(base, ctx);
    let base_w = base_box.width;

    // Check if the over decoration is a stretchy symbol that should scale to base width
    let sym = get_stretchy_overunder_sym(over);
    let over_box = if let Some(sym) = sym {
        make_stretchy_overunder_box(sym, base_w, ctx)
    } else {
        label.unwrap_or_else(|| {
            let over_ctx = ctx.with_style(ctx.style.sup());
            layout_node(over, &over_ctx)
        })
    };

    // KaTeX Rule 9: overline uses 3 × defaultRuleThickness gap
    let (gap, pad) = match sym {
        // KaTeX Rule 9: overline uses 3 × defaultRuleThickness gap
        Some("\u{203E}") => (3.0 * p.rule_thickness * size, 0.0),
        Some(_) => (p.big_op_spacing[2] * size, 0.0),
        None => label_above(p, size, over_box.depth),
    };
    stack_single_script(base_box, over_box, AccentPosition::Above, gap, pad)
}

pub(super) fn layout_underscript(base: &MathNode, under: &MathNode, ctx: &LayoutCtx) -> LayoutBox {
    let p = &ctx.params;
    let size = ctx.size();

    // An extensible arrow with a label that does not fit on the glyph.
    let mut label = None;
    if let Some(arrow_ch) = get_extensible_arrow_heap(base) {
        let under_ctx = ctx.with_style(ctx.style.sub());
        let under_box = layout_node(under, &under_ctx);
        if let Some(arrow_w) = extensible_arrow_width(arrow_ch, under_box.width, size) {
            let arrow_box =
                make_extensible_arrow_box(arrow_ch, arrow_w, size, p.axis_height * size);
            let arrow_a = arrow_box.height;

            let (gap, pad) = label_below(p, size, under_box.height);
            let max_w = arrow_box.width.max(under_box.width);
            let base_dx = (max_w - arrow_box.width) / 2.0;
            let under_dx = (max_w - under_box.width) / 2.0;
            let under_dy = arrow_box.depth + gap + under_box.height;
            let under_d = under_box.depth;

            let children = vec![
                PositionedBox::new(base_dx, 0.0, arrow_box),
                PositionedBox::new(under_dx, -under_dy, under_box),
            ];

            return LayoutBox {
                width: max_w,
                height: arrow_a,
                depth: under_dy + under_d + pad,
                kind: BoxKind::VBox { children },
            };
        }
        label = Some(under_box);
    }

    let base_box = layout_node(base, ctx);
    let base_w = base_box.width;

    // Check if the under decoration is a stretchy symbol that should scale to base width
    let sym = get_stretchy_overunder_sym(under);
    let under_box = if let Some(sym) = sym {
        make_stretchy_overunder_box(sym, base_w, ctx)
    } else {
        label.unwrap_or_else(|| {
            let under_ctx = ctx.with_style(ctx.style.sub());
            layout_node(under, &under_ctx)
        })
    };

    let (gap, pad) = match sym {
        Some(_) => (p.big_op_spacing[4] * size, 0.0),
        None => label_below(p, size, under_box.height),
    };
    stack_single_script(base_box, under_box, AccentPosition::Below, gap, pad)
}

pub(super) fn stack_single_script(
    base: LayoutBox,
    script: LayoutBox,
    position: AccentPosition,
    gap: f64,
    pad: f64,
) -> LayoutBox {
    let width = base.width.max(script.width);
    let y = match position {
        AccentPosition::Above => base.height + gap + script.depth,
        AccentPosition::Below => -(base.depth + gap + script.height),
    };
    let (height, depth) = match position {
        AccentPosition::Above => (y + script.height + pad, base.depth),
        AccentPosition::Below => (base.height, script.depth - y + pad),
    };
    let children = vec![
        PositionedBox::new((width - base.width) / 2.0, 0.0, base),
        PositionedBox::new((width - script.width) / 2.0, y, script),
    ];
    LayoutBox {
        width,
        height,
        depth,
        kind: BoxKind::VBox { children },
    }
}

pub(super) fn layout_underover(
    base: &MathNode,
    under: &MathNode,
    over: &MathNode,
    ctx: &LayoutCtx,
) -> LayoutBox {
    let p = &ctx.params;
    let size = ctx.size();

    // An extensible arrow with a label that does not fit on the glyph.
    let mut label = None;
    if let Some(arrow_ch) = get_extensible_arrow_heap(base) {
        let over_ctx = ctx.with_style(ctx.style.sup());
        let over_box = layout_node(over, &over_ctx);
        let under_ctx = ctx.with_style(ctx.style.sub());
        let under_box = layout_node(under, &under_ctx);
        if let Some(arrow_w) =
            extensible_arrow_width(arrow_ch, over_box.width.max(under_box.width), size)
        {
            let arrow_box =
                make_extensible_arrow_box(arrow_ch, arrow_w, size, p.axis_height * size);

            let (gap_above, pad_above) = label_above(p, size, over_box.depth);
            let (gap_below, pad_below) = label_below(p, size, under_box.height);
            let max_w = arrow_box.width.max(over_box.width).max(under_box.width);
            let base_dx = (max_w - arrow_box.width) / 2.0;
            let over_dx = (max_w - over_box.width) / 2.0;
            let under_dx = (max_w - under_box.width) / 2.0;
            let over_dy = arrow_box.height + gap_above + over_box.depth;
            let under_dy = arrow_box.depth + gap_below + under_box.height;
            let over_h = over_box.height;
            let under_d = under_box.depth;

            let children = vec![
                PositionedBox::new(over_dx, over_dy, over_box),
                PositionedBox::new(base_dx, 0.0, arrow_box),
                PositionedBox::new(under_dx, -under_dy, under_box),
            ];

            return LayoutBox {
                width: max_w,
                height: over_dy + over_h + pad_above,
                depth: under_dy + under_d + pad_below,
                kind: BoxKind::VBox { children },
            };
        }
        label = Some((over_box, under_box));
    }
    let (label_over, label_under) = label.unzip();

    let base_box = layout_node(base, ctx);
    let base_w = base_box.width;

    let over_sym = get_stretchy_overunder_sym(over);
    let over_box = if let Some(sym) = over_sym {
        make_stretchy_overunder_box(sym, base_w, ctx)
    } else {
        label_over.unwrap_or_else(|| {
            let over_ctx = ctx.with_style(ctx.style.sup());
            layout_node(over, &over_ctx)
        })
    };

    let under_sym = get_stretchy_overunder_sym(under);
    let under_box = if let Some(sym) = under_sym {
        make_stretchy_overunder_box(sym, base_w, ctx)
    } else {
        label_under.unwrap_or_else(|| {
            let under_ctx = ctx.with_style(ctx.style.sub());
            layout_node(under, &under_ctx)
        })
    };

    let (gap_above, pad_above) = match over_sym {
        Some("\u{203E}") => (3.0 * p.rule_thickness * size, 0.0),
        Some(_) => (p.big_op_spacing[2] * size, 0.0),
        None => label_above(p, size, over_box.depth),
    };
    let (gap_below, pad_below) = match under_sym {
        Some("\u{203E}") => (3.0 * p.rule_thickness * size, 0.0),
        Some(_) => (p.big_op_spacing[4] * size, 0.0),
        None => label_below(p, size, under_box.height),
    };
    let max_w = base_box.width.max(over_box.width).max(under_box.width);

    let base_dx = (max_w - base_box.width) / 2.0;
    let over_dx = (max_w - over_box.width) / 2.0;
    let under_dx = (max_w - under_box.width) / 2.0;

    let over_dy = base_box.height + gap_above + over_box.depth;
    let under_dy = base_box.depth + gap_below + under_box.height;

    // Capture dimensions before moving into children
    let over_h = over_box.height;
    let under_d = under_box.depth;
    let children = vec![
        PositionedBox::new(over_dx, over_dy, over_box),
        PositionedBox::new(base_dx, 0.0, base_box),
        PositionedBox::new(under_dx, -under_dy, under_box),
    ];

    LayoutBox {
        width: max_w,
        height: over_dy + over_h + pad_above,
        depth: under_dy + under_d + pad_below,
        kind: BoxKind::VBox { children },
    }
}

/// Check if a CompactNode (referenced by NodeId) is a stretchy overunder decoration symbol.
/// Returns the symbol string if so.
pub(super) fn get_stretchy_overunder_sym_c(arena: &AstArena, id: NodeId) -> Option<&'static str> {
    if let CompactNode::Symbol(_, sid) = *arena.node(id) {
        return canonical_stretchy_overunder(arena.str_val(sid));
    }
    None
}

/// Layout a big operator (LargeOp symbol) with limits above/below (arena path).
pub(super) fn layout_big_op_limits_arena(
    ast: &AstArena,
    base: NodeId,
    sub: Option<NodeId>,
    sup: Option<NodeId>,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    let p = &ctx.params;
    let size = ctx.size();

    // Build the operator glyph at display size
    let op_ch = large_op_char_c(ast, base).unwrap_or('\u{2211}');
    let op_size = size * metrics::display_op_scale(op_ch);
    let m = metrics::glyph_metrics_display(op_ch);
    let op_id = alloc_glyph_with_metrics(arena, op_ch, m, op_size, display_font(op_ch));

    let op_w = arena.get(op_id).width;
    let op_h = arena.get(op_id).height;
    let op_d = arena.get(op_id).depth;

    let mut total_h = op_h;
    let mut total_d = op_d;
    let mut max_w = op_w;

    let sup_id_opt = sup.map(|s| {
        let sup_ctx = ctx.with_style(ctx.style.sup());
        layout_node_arena(ast, s, arena, &sup_ctx)
    });
    let sub_id_opt = sub.map(|s| {
        let sub_ctx = ctx.with_style(ctx.style.sub());
        layout_node_arena(ast, s, arena, &sub_ctx)
    });

    let (sup_w_opt, sup_h_opt, sup_d_opt) = if let Some(sid) = sup_id_opt {
        let b = arena.get(sid);
        (b.width, b.height, b.depth)
    } else {
        (0.0, 0.0, 0.0)
    };
    let (sub_w_opt, sub_h_opt, sub_d_opt) = if let Some(sid) = sub_id_opt {
        let b = arena.get(sid);
        (b.width, b.height, b.depth)
    } else {
        (0.0, 0.0, 0.0)
    };

    // KaTeX assembleSupSub: gap = max(bigOpSpacing1, bigOpSpacing3 - sup.depth)
    let sup_gap = if sup_id_opt.is_some() {
        (p.big_op_spacing[0] * size).max(p.big_op_spacing[2] * size - sup_d_opt)
    } else {
        0.0
    };
    // KaTeX assembleSupSub: gap = max(bigOpSpacing2, bigOpSpacing4 - sub.height)
    let sub_gap = if sub_id_opt.is_some() {
        (p.big_op_spacing[1] * size).max(p.big_op_spacing[3] * size - sub_h_opt)
    } else {
        0.0
    };
    let padding = p.big_op_spacing[4] * size;

    if sup_id_opt.is_some() {
        max_w = max_w.max(sup_w_opt);
        total_h += sup_h_opt + sup_d_opt + sup_gap + padding;
    }
    if sub_id_opt.is_some() {
        max_w = max_w.max(sub_w_opt);
        total_d += sub_h_opt + sub_d_opt + sub_gap + padding;
    }

    let op_dx = (max_w - op_w) / 2.0;

    let children_start = arena.begin_children();

    if let Some(sid) = sup_id_opt {
        let sup_dx = (max_w - sup_w_opt) / 2.0;
        let sup_dy = op_h + sup_gap + sup_d_opt;
        arena.push_child(ArenaPositionedBox {
            dx: sup_dx,
            dy: sup_dy,
            id: sid,
        });
    }
    arena.push_child(ArenaPositionedBox {
        dx: op_dx,
        dy: 0.0,
        id: op_id,
    });
    if let Some(sid) = sub_id_opt {
        let sub_dx = (max_w - sub_w_opt) / 2.0;
        let sub_dy = -(op_d + sub_gap + sub_h_opt);
        arena.push_child(ArenaPositionedBox {
            dx: sub_dx,
            dy: sub_dy,
            id: sid,
        });
    }

    let children = arena.finish_children(children_start);

    arena.alloc(ArenaLayoutBox {
        width: max_w,
        height: total_h,
        depth: total_d,
        kind: ArenaBoxKind::HBox { children },
    })
}

/// Layout a named operator (e.g. \lim, \min, \max) with limits above/below (arena path).
pub(super) fn layout_op_limits_above_below_arena(
    ast: &AstArena,
    base: NodeId,
    sub: Option<NodeId>,
    sup: Option<NodeId>,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    let p = &ctx.params;
    let size = ctx.size();

    // Layout the operator base normally (e.g. "lim" as text)
    let op_id = layout_node_arena(ast, base, arena, ctx);

    let op_w = arena.get(op_id).width;
    let op_h = arena.get(op_id).height;
    let op_d = arena.get(op_id).depth;

    let mut total_h = op_h;
    let mut total_d = op_d;
    let mut max_w = op_w;

    let sup_id_opt = sup.filter(|s| s.is_some()).map(|s| {
        let sup_ctx = ctx.with_style(ctx.style.sup());
        layout_node_arena(ast, s, arena, &sup_ctx)
    });
    let sub_id_opt = sub.filter(|s| s.is_some()).map(|s| {
        let sub_ctx = ctx.with_style(ctx.style.sub());
        layout_node_arena(ast, s, arena, &sub_ctx)
    });

    let (sup_w_opt, sup_h_opt, sup_d_opt) = if let Some(sid) = sup_id_opt {
        let b = arena.get(sid);
        (b.width, b.height, b.depth)
    } else {
        (0.0, 0.0, 0.0)
    };
    let (sub_w_opt, sub_h_opt, sub_d_opt) = if let Some(sid) = sub_id_opt {
        let b = arena.get(sid);
        (b.width, b.height, b.depth)
    } else {
        (0.0, 0.0, 0.0)
    };

    // KaTeX assembleSupSub: gap = max(bigOpSpacing1, bigOpSpacing3 - sup.depth)
    let sup_gap = if sup_id_opt.is_some() {
        (p.big_op_spacing[0] * size).max(p.big_op_spacing[2] * size - sup_d_opt)
    } else {
        0.0
    };
    // KaTeX assembleSupSub: gap = max(bigOpSpacing2, bigOpSpacing4 - sub.height)
    let sub_gap = if sub_id_opt.is_some() {
        (p.big_op_spacing[1] * size).max(p.big_op_spacing[3] * size - sub_h_opt)
    } else {
        0.0
    };
    let padding = p.big_op_spacing[4] * size;

    if sup_id_opt.is_some() {
        max_w = max_w.max(sup_w_opt);
        total_h += sup_h_opt + sup_d_opt + sup_gap + padding;
    }
    if sub_id_opt.is_some() {
        max_w = max_w.max(sub_w_opt);
        total_d += sub_h_opt + sub_d_opt + sub_gap + padding;
    }

    let op_dx = (max_w - op_w) / 2.0;

    let children_start = arena.begin_children();

    if let Some(sid) = sup_id_opt {
        let sup_dx = (max_w - sup_w_opt) / 2.0;
        let sup_dy = op_h + sup_gap + sup_d_opt;
        arena.push_child(ArenaPositionedBox {
            dx: sup_dx,
            dy: sup_dy,
            id: sid,
        });
    }
    arena.push_child(ArenaPositionedBox {
        dx: op_dx,
        dy: 0.0,
        id: op_id,
    });
    if let Some(sid) = sub_id_opt {
        let sub_dx = (max_w - sub_w_opt) / 2.0;
        let sub_dy = -(op_d + sub_gap + sub_h_opt);
        arena.push_child(ArenaPositionedBox {
            dx: sub_dx,
            dy: sub_dy,
            id: sid,
        });
    }

    let children = arena.finish_children(children_start);

    arena.alloc(ArenaLayoutBox {
        width: max_w,
        height: total_h,
        depth: total_d,
        kind: ArenaBoxKind::HBox { children },
    })
}

pub(super) fn layout_nary_arena(
    ast: &AstArena,
    spec: NaryOp<'_>,
    sub: NodeId,
    sup: NodeId,
    body: NodeId,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    let NaryOp {
        op, color, limits, ..
    } = spec;
    let p = &ctx.params;
    let size = ctx.size();
    // The space between the operator and its operand.
    let thin_space = body
        .is_some()
        .then(|| spacing::nary_body_atom_c(ast, body, ctx.branch_style()))
        .flatten()
        .map_or(0.0, |atom| {
            spacing::inter_atom_space(AtomType::Op, atom, ctx.branch_style()) * size
        });

    let sign = spec.sign(ctx.branch_style(), size, ctx.glyph_scale);
    let op_size = sign.size;
    let op_id = sign.layout_arena(arena);
    let op_id = match color {
        Some(color) => layout_color_arena(color, op_id, arena),
        None => op_id,
    };

    // TeX: center the large operator on the math axis.
    let op_h_raw = arena.get(op_id).height;
    let op_d_raw = arena.get(op_id).depth;
    let axis_delta = if ctx.branch_style().is_display() || metrics::is_integral(op) {
        p.axis_height * size - (op_h_raw - op_d_raw) / 2.0
    } else {
        0.0
    };

    let body_id = if body.is_some() {
        layout_node_arena(ast, body, arena, ctx)
    } else {
        arena.alloc(ArenaLayoutBox::kern(0.0))
    };
    // Italic correction of the operator glyph (lost once it is wrapped in an
    // HBox), used to offset side-set scripts diagonally (e.g. integral limits).
    let op_ic = sign.metrics.italic * op_size;
    let body_w = arena.get(body_id).width;
    let body_h = arena.get(body_id).height;
    let body_d = arena.get(body_id).depth;

    let use_limits = match limits {
        LimitStyle::AboveBelow => true,
        LimitStyle::SubSup => false,
        // Integrals default to side-limits (nolimits); sums/products to above/below in display.
        LimitStyle::Default => ctx.branch_style().is_display() && !is_integral_operator(op),
    };

    if use_limits {
        // Limits above/below
        let op_w = arena.get(op_id).width;
        let op_h = arena.get(op_id).height;
        let op_d = arena.get(op_id).depth;

        let eff_op_h = op_h + axis_delta;
        let eff_op_d = (op_d - axis_delta).max(0.0);
        let mut total_h = eff_op_h;
        let mut total_d = eff_op_d;
        let mut max_w = op_w;

        let sup_id_opt = if sup.is_some() {
            let sup_ctx = ctx.with_style(ctx.style.sup());
            let sid = layout_node_arena(ast, sup, arena, &sup_ctx);
            Some(sid)
        } else {
            None
        };
        let sub_id_opt = if sub.is_some() {
            let sub_ctx = ctx.with_style(ctx.style.sub());
            let sid = layout_node_arena(ast, sub, arena, &sub_ctx);
            Some(sid)
        } else {
            None
        };

        // Read dimensions for sup/sub
        let (sup_w_opt, sup_h_opt, sup_d_opt) = if let Some(sid) = sup_id_opt {
            let b = arena.get(sid);
            (b.width, b.height, b.depth)
        } else {
            (0.0, 0.0, 0.0)
        };
        let (sub_w_opt, sub_h_opt, sub_d_opt) = if let Some(sid) = sub_id_opt {
            let b = arena.get(sid);
            (b.width, b.height, b.depth)
        } else {
            (0.0, 0.0, 0.0)
        };

        // KaTeX assembleSupSub: gap = max(bigOpSpacing1, bigOpSpacing3 - sup.depth)
        let sup_gap = if sup_id_opt.is_some() {
            (p.big_op_spacing[0] * size).max(p.big_op_spacing[2] * size - sup_d_opt)
        } else {
            0.0
        };
        // KaTeX assembleSupSub: gap = max(bigOpSpacing2, bigOpSpacing4 - sub.height)
        let sub_gap = if sub_id_opt.is_some() {
            (p.big_op_spacing[1] * size).max(p.big_op_spacing[3] * size - sub_h_opt)
        } else {
            0.0
        };
        let padding = p.big_op_spacing[4] * size;

        if sup_id_opt.is_some() {
            max_w = max_w.max(sup_w_opt);
            total_h += sup_h_opt + sup_d_opt + sup_gap + padding;
        }
        if sub_id_opt.is_some() {
            max_w = max_w.max(sub_w_opt);
            total_d += sub_h_opt + sub_d_opt + sub_gap + padding;
        }

        let op_dx = (max_w - op_w) / 2.0;

        let children_start = arena.begin_children();

        if let Some(sid) = sup_id_opt {
            let sup_dx = (max_w - sup_w_opt) / 2.0 + op_ic / 2.0;
            let sup_dy = eff_op_h + sup_gap + sup_d_opt;
            arena.push_child(ArenaPositionedBox {
                dx: sup_dx,
                dy: sup_dy,
                id: sid,
            });
        }
        arena.push_child(ArenaPositionedBox {
            dx: op_dx,
            dy: axis_delta,
            id: op_id,
        });
        if let Some(sid) = sub_id_opt {
            let sub_dx = (max_w - sub_w_opt) / 2.0 - op_ic / 2.0;
            let sub_dy = -(eff_op_d + sub_gap + sub_h_opt);
            arena.push_child(ArenaPositionedBox {
                dx: sub_dx,
                dy: sub_dy,
                id: sid,
            });
        }

        // Body follows
        let nary_width = max_w;
        arena.push_child(ArenaPositionedBox {
            dx: nary_width + thin_space,
            dy: 0.0,
            id: body_id,
        });
        let children = arena.finish_children(children_start);

        arena.alloc(ArenaLayoutBox {
            width: nary_width + thin_space + body_w,
            height: total_h.max(body_h),
            depth: total_d.max(body_d),
            kind: ArenaBoxKind::HBox { children },
        })
    } else {
        // As sub/superscripts

        // Wrap large-op glyph in HBox so is_char_box returns false in subsup layout.
        // KaTeX does not treat large operator symbols as character boxes, allowing
        // the sup_drop term (base.height - supDrop) to position scripts proportionally.
        // Apply axis_delta to center the operator on the math axis (TeX Rule 13a/13b).
        let op_glyph_id = {
            let b = arena.get(op_id);
            let w = b.width;
            let (h, d) = side_script_frame(op, ctx.branch_style(), op_size, b.height, b.depth);
            let (h, d) = if sub.is_some() || sup.is_some() {
                (h, d)
            } else {
                (b.height, b.depth)
            };
            let h = h + axis_delta;
            let d = (d - axis_delta).max(0.0);
            let cs = arena.begin_children();
            arena.push_child(ArenaPositionedBox {
                dx: 0.0,
                dy: axis_delta,
                id: op_id,
            });
            let children = arena.finish_children(cs);
            arena.alloc(ArenaLayoutBox {
                width: w,
                height: h,
                depth: d,
                kind: ArenaBoxKind::HBox { children },
            })
        };

        if sub.is_some() && sup.is_some() {
            let result_id =
                layout_subsup_from_box_arena(op_glyph_id, op_ic, ast, sub, sup, arena, ctx);
            return build_hbox_arena(result_id, body_id, thin_space, arena);
        } else if sub.is_some() {
            let result_id =
                layout_subscript_from_box_arena(op_glyph_id, op_ic, ast, sub, arena, ctx);
            return build_hbox_arena(result_id, body_id, thin_space, arena);
        } else if sup.is_some() {
            let result_id = layout_superscript_from_box_arena(op_glyph_id, ast, sup, arena, ctx);
            return build_hbox_arena(result_id, body_id, thin_space, arena);
        }

        // Just op + body
        let op_w = arena.get(op_glyph_id).width;
        let op_h = arena.get(op_glyph_id).height;
        let op_d = arena.get(op_glyph_id).depth;

        let children_start = arena.begin_children();
        arena.push_child(ArenaPositionedBox {
            dx: 0.0,
            dy: 0.0,
            id: op_glyph_id,
        });
        arena.push_child(ArenaPositionedBox {
            dx: op_w + thin_space,
            dy: 0.0,
            id: body_id,
        });
        let children = arena.finish_children(children_start);

        arena.alloc(ArenaLayoutBox {
            width: op_w + thin_space + body_w,
            height: op_h.max(body_h),
            depth: op_d.max(body_d),
            kind: ArenaBoxKind::HBox { children },
        })
    }
}

pub(super) fn layout_overscript_arena(
    ast: &AstArena,
    base: NodeId,
    over: NodeId,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    let p = &ctx.params;
    let size = ctx.size();

    // An extensible arrow with a label that does not fit on the glyph.
    let mut label = None;
    if let Some(arrow_ch) = get_extensible_arrow_c(ast, base) {
        let over_ctx = ctx.with_style(ctx.style.sup());
        let over_id = layout_node_arena(ast, over, arena, &over_ctx);
        let over_w = arena.get(over_id).width;
        let over_h = arena.get(over_id).height;
        let over_d = arena.get(over_id).depth;

        if let Some(arrow_w) = extensible_arrow_width(arrow_ch, over_w, size) {
            let (_aw, arrow_a, arrow_d) =
                extensible_arrow_dims(arrow_w, size, p.axis_height * size);
            let arrow_id = arena.alloc(ArenaLayoutBox {
                width: arrow_w,
                height: arrow_a,
                depth: arrow_d,
                kind: ArenaBoxKind::SvgPath(stretchy_arrow_svg(arrow_ch, arrow_w, size)),
            });

            let (gap, pad) = label_above(p, size, over_d);
            let max_w = arrow_w.max(over_w);
            let base_dx = (max_w - arrow_w) / 2.0;
            let over_dx = (max_w - over_w) / 2.0;
            let over_dy = arrow_a + gap + over_d;

            let children_start = arena.begin_children();
            arena.push_child(ArenaPositionedBox {
                dx: base_dx,
                dy: 0.0,
                id: arrow_id,
            });
            arena.push_child(ArenaPositionedBox {
                dx: over_dx,
                dy: over_dy,
                id: over_id,
            });
            let children = arena.finish_children(children_start);

            return arena.alloc(ArenaLayoutBox {
                width: max_w,
                height: over_dy + over_h + pad,
                depth: arrow_d,
                kind: ArenaBoxKind::VBox { children },
            });
        }
        label = Some(over_id);
    }

    let base_id = layout_node_arena(ast, base, arena, ctx);

    let base_w = arena.get(base_id).width;

    // Check if the over node is a stretchy decoration symbol
    let sym = get_stretchy_overunder_sym_c(ast, over);
    let over_id = if let Some(sym) = sym {
        make_stretchy_overunder_arena(sym, base_w, arena, ctx)
    } else {
        label.unwrap_or_else(|| {
            let over_ctx = ctx.with_style(ctx.style.sup());
            layout_node_arena(ast, over, arena, &over_ctx)
        })
    };

    let (gap, pad) = match sym {
        // KaTeX Rule 9: overline uses 3 × defaultRuleThickness gap
        Some("\u{203E}") => (3.0 * p.rule_thickness * size, 0.0),
        Some(_) => (p.big_op_spacing[2] * size, 0.0),
        None => label_above(p, size, arena.get(over_id).depth),
    };
    stack_single_script_arena(base_id, over_id, AccentPosition::Above, gap, pad, arena)
}

pub(super) fn layout_underscript_arena(
    ast: &AstArena,
    base: NodeId,
    under: NodeId,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    let p = &ctx.params;
    let size = ctx.size();

    // An extensible arrow with a label that does not fit on the glyph.
    let mut label = None;
    if let Some(arrow_ch) = get_extensible_arrow_c(ast, base) {
        let under_ctx = ctx.with_style(ctx.style.sub());
        let under_id = layout_node_arena(ast, under, arena, &under_ctx);
        let under_w = arena.get(under_id).width;
        let under_h = arena.get(under_id).height;
        let under_d = arena.get(under_id).depth;

        if let Some(arrow_w) = extensible_arrow_width(arrow_ch, under_w, size) {
            let (_aw, arrow_a, arrow_d) =
                extensible_arrow_dims(arrow_w, size, p.axis_height * size);
            let arrow_id = arena.alloc(ArenaLayoutBox {
                width: arrow_w,
                height: arrow_a,
                depth: arrow_d,
                kind: ArenaBoxKind::SvgPath(stretchy_arrow_svg(arrow_ch, arrow_w, size)),
            });

            let (gap, pad) = label_below(p, size, under_h);
            let max_w = arrow_w.max(under_w);
            let base_dx = (max_w - arrow_w) / 2.0;
            let under_dx = (max_w - under_w) / 2.0;
            let under_dy = arrow_d + gap + under_h;

            let children_start = arena.begin_children();
            arena.push_child(ArenaPositionedBox {
                dx: base_dx,
                dy: 0.0,
                id: arrow_id,
            });
            arena.push_child(ArenaPositionedBox {
                dx: under_dx,
                dy: -under_dy,
                id: under_id,
            });
            let children = arena.finish_children(children_start);

            return arena.alloc(ArenaLayoutBox {
                width: max_w,
                height: arrow_a,
                depth: under_dy + under_d + pad,
                kind: ArenaBoxKind::VBox { children },
            });
        }
        label = Some(under_id);
    }

    let base_id = layout_node_arena(ast, base, arena, ctx);

    let base_w = arena.get(base_id).width;

    let sym = get_stretchy_overunder_sym_c(ast, under);
    let under_id = if let Some(sym) = sym {
        make_stretchy_overunder_arena(sym, base_w, arena, ctx)
    } else {
        label.unwrap_or_else(|| {
            let under_ctx = ctx.with_style(ctx.style.sub());
            layout_node_arena(ast, under, arena, &under_ctx)
        })
    };

    let (gap, pad) = match sym {
        Some(_) => (p.big_op_spacing[4] * size, 0.0),
        None => label_below(p, size, arena.get(under_id).height),
    };
    stack_single_script_arena(base_id, under_id, AccentPosition::Below, gap, pad, arena)
}

pub(super) fn stack_single_script_arena(
    base: LayoutBoxId,
    script: LayoutBoxId,
    position: AccentPosition,
    gap: f64,
    pad: f64,
    arena: &mut LayoutArena,
) -> LayoutBoxId {
    let b = arena.get(base);
    let s = arena.get(script);
    let width = b.width.max(s.width);
    let y = match position {
        AccentPosition::Above => b.height + gap + s.depth,
        AccentPosition::Below => -(b.depth + gap + s.height),
    };
    let (height, depth) = match position {
        AccentPosition::Above => (y + s.height + pad, b.depth),
        AccentPosition::Below => (b.height, s.depth - y + pad),
    };
    let base_x = (width - b.width) / 2.0;
    let script_x = (width - s.width) / 2.0;
    let start = arena.begin_children();
    arena.push_child(ArenaPositionedBox {
        dx: base_x,
        dy: 0.0,
        id: base,
    });
    arena.push_child(ArenaPositionedBox {
        dx: script_x,
        dy: y,
        id: script,
    });
    let children = arena.finish_children(start);
    arena.alloc(ArenaLayoutBox {
        width,
        height,
        depth,
        kind: ArenaBoxKind::VBox { children },
    })
}

pub(super) fn layout_underover_arena(
    ast: &AstArena,
    base: NodeId,
    under: NodeId,
    over: NodeId,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    let p = &ctx.params;
    let size = ctx.size();

    // An extensible arrow with a label that does not fit on the glyph.
    let mut label = None;
    if let Some(arrow_ch) = get_extensible_arrow_c(ast, base) {
        let over_ctx = ctx.with_style(ctx.style.sup());
        let over_id = layout_node_arena(ast, over, arena, &over_ctx);
        let under_ctx = ctx.with_style(ctx.style.sub());
        let under_id = layout_node_arena(ast, under, arena, &under_ctx);

        let over_w = arena.get(over_id).width;
        let over_h = arena.get(over_id).height;
        let over_d = arena.get(over_id).depth;
        let under_w = arena.get(under_id).width;
        let under_h = arena.get(under_id).height;
        let under_d = arena.get(under_id).depth;

        if let Some(arrow_w) = extensible_arrow_width(arrow_ch, over_w.max(under_w), size) {
            let (_aw, arrow_a, arrow_d) =
                extensible_arrow_dims(arrow_w, size, p.axis_height * size);
            let arrow_id = arena.alloc(ArenaLayoutBox {
                width: arrow_w,
                height: arrow_a,
                depth: arrow_d,
                kind: ArenaBoxKind::SvgPath(stretchy_arrow_svg(arrow_ch, arrow_w, size)),
            });

            let (gap_above, pad_above) = label_above(p, size, over_d);
            let (gap_below, pad_below) = label_below(p, size, under_h);
            let max_w = arrow_w.max(over_w).max(under_w);
            let base_dx = (max_w - arrow_w) / 2.0;
            let over_dx = (max_w - over_w) / 2.0;
            let under_dx = (max_w - under_w) / 2.0;
            let over_dy = arrow_a + gap_above + over_d;
            let under_dy = arrow_d + gap_below + under_h;

            let children_start = arena.begin_children();
            arena.push_child(ArenaPositionedBox {
                dx: over_dx,
                dy: over_dy,
                id: over_id,
            });
            arena.push_child(ArenaPositionedBox {
                dx: base_dx,
                dy: 0.0,
                id: arrow_id,
            });
            arena.push_child(ArenaPositionedBox {
                dx: under_dx,
                dy: -under_dy,
                id: under_id,
            });
            let children = arena.finish_children(children_start);

            return arena.alloc(ArenaLayoutBox {
                width: max_w,
                height: over_dy + over_h + pad_above,
                depth: under_dy + under_d + pad_below,
                kind: ArenaBoxKind::VBox { children },
            });
        }
        label = Some((over_id, under_id));
    }
    let (label_over, label_under) = label.unzip();

    let base_id = layout_node_arena(ast, base, arena, ctx);

    let base_w = arena.get(base_id).width;
    let base_h = arena.get(base_id).height;
    let base_d = arena.get(base_id).depth;

    let over_sym = get_stretchy_overunder_sym_c(ast, over);
    let over_id = if let Some(sym) = over_sym {
        make_stretchy_overunder_arena(sym, base_w, arena, ctx)
    } else {
        label_over.unwrap_or_else(|| {
            let over_ctx = ctx.with_style(ctx.style.sup());
            layout_node_arena(ast, over, arena, &over_ctx)
        })
    };

    let under_sym = get_stretchy_overunder_sym_c(ast, under);
    let under_id = if let Some(sym) = under_sym {
        make_stretchy_overunder_arena(sym, base_w, arena, ctx)
    } else {
        label_under.unwrap_or_else(|| {
            let under_ctx = ctx.with_style(ctx.style.sub());
            layout_node_arena(ast, under, arena, &under_ctx)
        })
    };

    let over_w = arena.get(over_id).width;
    let over_h = arena.get(over_id).height;
    let over_d = arena.get(over_id).depth;
    let under_w = arena.get(under_id).width;
    let under_h = arena.get(under_id).height;
    let under_d = arena.get(under_id).depth;

    let (gap_above, pad_above) = match over_sym {
        Some("\u{203E}") => (3.0 * p.rule_thickness * size, 0.0),
        Some(_) => (p.big_op_spacing[2] * size, 0.0),
        None => label_above(p, size, over_d),
    };
    let (gap_below, pad_below) = match under_sym {
        Some("\u{203E}") => (3.0 * p.rule_thickness * size, 0.0),
        Some(_) => (p.big_op_spacing[4] * size, 0.0),
        None => label_below(p, size, under_h),
    };
    let max_w = base_w.max(over_w).max(under_w);

    let base_dx = (max_w - base_w) / 2.0;
    let over_dx = (max_w - over_w) / 2.0;
    let under_dx = (max_w - under_w) / 2.0;

    let over_dy = base_h + gap_above + over_d;
    let under_dy = base_d + gap_below + under_h;

    let children_start = arena.begin_children();
    arena.push_child(ArenaPositionedBox {
        dx: over_dx,
        dy: over_dy,
        id: over_id,
    });
    arena.push_child(ArenaPositionedBox {
        dx: base_dx,
        dy: 0.0,
        id: base_id,
    });
    arena.push_child(ArenaPositionedBox {
        dx: under_dx,
        dy: -under_dy,
        id: under_id,
    });
    let children = arena.finish_children(children_start);

    arena.alloc(ArenaLayoutBox {
        width: max_w,
        height: over_dy + over_h + pad_above,
        depth: under_dy + under_d + pad_below,
        kind: ArenaBoxKind::VBox { children },
    })
}
