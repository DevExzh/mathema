//! The signs shared by bare large operators, n-ary operators and their limits.

use super::*;

/// A multiple integral is one operator for spacing. Its side scripts
/// belong to the last integral, while \limits applies to the whole box.
#[derive(Clone, Copy)]
pub(super) enum LargeOp {
    Glyph(char),
    Integrals(u8),
    DottedIntegral,
}

impl From<char> for LargeOp {
    fn from(ch: char) -> Self {
        match ch {
            '∬' => Self::Integrals(2),
            '∭' => Self::Integrals(3),
            '⨌' => Self::Integrals(4),
            _ => Self::Glyph(ch),
        }
    }
}

impl LargeOp {
    pub(super) fn glyph(self) -> char {
        match self {
            Self::Glyph(ch) => ch,
            _ => '∫',
        }
    }

    pub(super) fn is_multiple(self) -> bool {
        !matches!(self, Self::Glyph(_))
    }

    // amsmath's \ints@b puts this kern inside the operator and its
    // negative outside. A wide limit therefore adds only its excess
    // over the padded width, and both limits are centred further left.
    pub(super) fn limit_kern(self, style: MathStyle, size: f64) -> f64 {
        if self.is_multiple() {
            let mu = TexParams::for_size_class(style.size_class()).quad * size / 18.0;
            if style.is_display() {
                9.0 * mu
            } else {
                7.0 * mu
            }
        } else {
            0.0
        }
    }
}

pub(super) fn dotted_integral(node: &MathNode) -> bool {
    matches!(node, MathNode::Row(nodes) if crate::ast::normalize::is_idotsint_math(nodes)
        && !nodes.iter().any(|n| matches!(n, MathNode::Attributed { .. })))
}

pub(super) fn dotted_integral_c(ast: &AstArena, id: NodeId) -> bool {
    matches!(*ast.node(id), CompactNode::Row(span)
        if crate::ast::normalize::is_idotsint_ids(ast, ast.children(span))
            && ast.children(span).iter().all(|&child| ast.attrs(child).is_none()))
}

/// The sign of an operator, shared by n-ary nodes and bare MathML signs.
pub(super) struct OperatorSign {
    ch: char,
    pub(super) size: f64,
    pub(super) metrics: GlyphMetrics,
    font: FontId,
    composition: Option<IntegralLayout>,
}

/// Positions in the sign's coordinate system. A dotted integral has
/// only the two end signs, with three centred dots between them.
struct IntegralLayout {
    count: u8,
    step: f64,
    dots: Option<IntegralDots>,
}

struct IntegralDots {
    size: f64,
    start: f64,
    step: f64,
}

impl OperatorSign {
    pub(super) fn new(op: LargeOp, style: MathStyle, size: f64, scale: f64) -> Self {
        let ch = op.glyph();
        let (factor, mut metrics, font) = if style.is_display() {
            (
                metrics::display_op_scale(ch),
                metrics::glyph_metrics_display(ch),
                display_font(ch),
            )
        } else {
            (1.0, metrics::glyph_metrics(ch), FontId::Math)
        };
        let composition = op.is_multiple().then(|| {
            // cmex10 and cmex7 advances and italic corrections. Keep the
            // height and depth of the Latin Modern glyph we actually draw.
            let (advance, italic) = style.choose(
                (1.0, 4.0 / 9.0),
                (2.0 / 3.0, 7.0 / 36.0),
                (0.769845, 0.21528),
                (0.769845, 0.21528),
            );
            metrics.width = (advance - italic) / factor;
            metrics.italic = italic / factor;
            let size = size * scale;
            let mu = TexParams::for_size_class(style.size_class()).quad * size / 18.0;
            let width = advance * size;
            if let LargeOp::Integrals(count) = op {
                // Op-Op glue (3mu) plus \intkern@ (-6mu, -9mu in display).
                let kern = if style.is_display() { -6.0 } else { -3.0 };
                return IntegralLayout {
                    count,
                    step: width + kern * mu,
                    dots: None,
                };
            }

            // \intdots@: three \cdotp (cmsy10, cmsy7, cmsy5), with
            // thin glue at both ends and style-dependent internal kerns.
            let dot = style.choose(5.0 / 18.0, 5.0 / 18.0, 19.0 / 56.0, 11.0 / 24.0) * size;
            let gap = style.choose(3.0, 1.5, 1.0, 1.0) * mu;
            // Latin Modern centres the dot on the math axis already.
            let drawn = metrics::glyph_metrics('⋅');
            let dots = IntegralDots {
                size,
                start: width + 3.0 * mu + (dot - drawn.advance() * size) / 2.0,
                step: dot + gap,
            };
            IntegralLayout {
                count: 2,
                step: width + 6.0 * mu + 3.0 * dot + 2.0 * gap,
                dots: Some(dots),
            }
        });
        Self {
            ch,
            size: size * factor * scale,
            metrics,
            font,
            composition,
        }
    }

    pub(super) fn layout(&self) -> LayoutBox {
        let glyph = LayoutBox::glyph_with_metrics(self.ch, self.metrics, self.size, self.font);
        let Some(layout) = &self.composition else {
            return glyph;
        };
        let mut children = Vec::with_capacity(layout.len());
        let dot = layout
            .dots
            .as_ref()
            .map(|dots| LayoutBox::glyph('⋅', dots.size, false));
        layout.place(&glyph, dot.as_ref(), |dx, child| {
            children.push(PositionedBox::new(dx, 0.0, child.clone()));
        });
        LayoutBox {
            width: layout.last() + glyph.width,
            height: glyph.height,
            depth: glyph.depth,
            kind: BoxKind::HBox { children },
        }
    }

    pub(super) fn layout_arena(&self, arena: &mut LayoutArena) -> LayoutBoxId {
        let glyph = alloc_glyph_with_metrics(arena, self.ch, self.metrics, self.size, self.font);
        let Some(layout) = &self.composition else {
            return glyph;
        };
        let dot = layout
            .dots
            .as_ref()
            .map(|dots| alloc_glyph_font(arena, '⋅', dots.size, false, FontId::Math));
        let start = arena.begin_children();
        layout.place(glyph, dot, |dx, id| {
            arena.push_child(ArenaPositionedBox { dx, dy: 0.0, id });
        });
        let children = arena.finish_children(start);
        let b = arena.get(glyph);
        arena.alloc(ArenaLayoutBox {
            width: layout.last() + b.width,
            height: b.height,
            depth: b.depth,
            kind: ArenaBoxKind::HBox { children },
        })
    }
}

impl IntegralLayout {
    fn len(&self) -> usize {
        if self.dots.is_some() {
            5
        } else {
            self.count.into()
        }
    }

    fn last(&self) -> f64 {
        f64::from(self.count - 1) * self.step
    }

    fn place<T: Copy>(&self, sign: T, dot: Option<T>, mut push: impl FnMut(f64, T)) {
        push(0.0, sign);
        if let (Some(dots), Some(dot)) = (&self.dots, dot) {
            for i in 0..3 {
                push(dots.start + f64::from(i) * dots.step, dot);
            }
        }
        for i in 1..self.count {
            push(f64::from(i) * self.step, sign);
        }
    }
}

/// In script sizes the 3mu next to a multiple integral uses the
/// same symbol-font quad as the glue between its signs.
pub(super) fn multiple_integral(node: &MathNode) -> bool {
    let base = match node {
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. }
        | MathNode::Overscript { base, .. }
        | MathNode::Underscript { base, .. }
        | MathNode::UnderOver { base, .. } => &**base,
        _ => node,
    };
    let base = match base {
        MathNode::MathAtom {
            atom_type: MathAtomType::Op,
            content,
        } => &**content,
        _ => base,
    };
    match base {
        MathNode::Nary { op, .. } => LargeOp::from(*op).is_multiple(),
        _ => {
            dotted_integral(base)
                || large_op_char(base).is_some_and(|ch| LargeOp::from(ch).is_multiple())
        },
    }
}

pub(super) fn multiple_integral_c(ast: &AstArena, id: NodeId) -> bool {
    let base = match *ast.node(id) {
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
        | CompactNode::Overscript { base, .. }
        | CompactNode::Underscript { base, .. }
        | CompactNode::UnderOver { base, .. } => base,
        _ => id,
    };
    let base = match *ast.node(base) {
        CompactNode::MathAtom {
            atom_type: MathAtomType::Op,
            content,
        } => content,
        _ => base,
    };
    match *ast.node(base) {
        CompactNode::Nary { op, .. } => LargeOp::from(op).is_multiple(),
        _ => {
            dotted_integral_c(ast, base)
                || large_op_char_c(ast, base).is_some_and(|ch| LargeOp::from(ch).is_multiple())
        },
    }
}
