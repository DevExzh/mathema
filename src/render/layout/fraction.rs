use super::*;

// amsmath's `\cfrac` wraps its numerator in TeX's math strut before applying
// `\displaystyle\frac`. These are the 10pt Latin Modern Math strut extents
// (0.84em above and 0.36em below the baseline), scaled with the current size.
const CONTINUED_STRUT_HEIGHT: f64 = 0.84;
const CONTINUED_STRUT_DEPTH: f64 = 0.36;

/// The rule of a fraction: TeX's θ, in ems.
struct Rule {
    thickness: f64,
    /// What the parts clear the rule by.
    gaps: Gaps,
}

/// What the numerator and denominator clear a fraction rule by.
#[derive(Clone, Copy, PartialEq)]
enum Gaps {
    /// The default rule: Rule 15d's multiples of the default thickness of
    /// the TeX parameters.
    Default,
    /// A TeX dimension: Rule 15d's multiples of the rule itself.
    Multiples,
    /// A MathML rule: the font's gap minima at the fraction's size
    /// (MathML Core).
    Font,
}

impl Rule {
    fn new(
        kind: FractionKind,
        thickness: Option<RuleThickness>,
        p: &TexParams,
        size: f64,
        style: MathStyle,
        size_scale: f64,
    ) -> Self {
        let default = p.rule_thickness * size;
        let no_rule = |given: RuleThickness| {
            given.is_zero() || (given.is_negative() && !given.clears_by_multiples())
        };
        let none = Self {
            thickness: 0.0,
            gaps: Gaps::Default,
        };
        match (kind, thickness) {
            (FractionKind::NoBar, _) => none,
            (kind, Some(given)) if kind != FractionKind::Skewed && no_rule(given) => none,
            (FractionKind::Skewed, _) | (_, None) => Self {
                thickness: default,
                gaps: Gaps::Default,
            },
            (_, Some(given)) => {
                // A MathML multiple multiplies the font's rule at the
                // fraction's own size, not TeX's script-font parameter.
                let native = math_table::math_constants()
                    .map_or(default, |c| c.fraction_rule_thickness * size);
                let thickness = given.resolve_em(native, style, size_scale);
                Self {
                    // A rule beyond TeX's largest dimension is no rule a
                    // reader can produce; keep the box finite.
                    thickness: if thickness.is_finite() {
                        thickness.clamp(-MAX_RULE_EM, MAX_RULE_EM)
                    } else {
                        default
                    },
                    gaps: if given.clears_by_multiples() {
                        Gaps::Multiples
                    } else {
                        Gaps::Font
                    },
                }
            },
        }
    }

    /// The minimum clearance between the rule and the numerator and the
    /// denominator. Rule 15d's φ is 3θ in display style and θ otherwise; the
    /// default rule's θ is the TeX parameters' at `gap_size`. A MathML rule
    /// takes the font's gap minima at the fraction's `size`.
    fn clearance(&self, display: bool, p: &TexParams, gap_size: f64, size: f64) -> (f64, f64) {
        let theta = match self.gaps {
            Gaps::Multiples => self.thickness,
            Gaps::Default => p.rule_thickness * gap_size,
            Gaps::Font => {
                if let Some(c) = math_table::math_constants() {
                    return if display {
                        (
                            c.fraction_num_display_gap * size,
                            c.fraction_denom_display_gap * size,
                        )
                    } else {
                        (c.fraction_num_gap * size, c.fraction_denom_gap * size)
                    };
                }
                p.rule_thickness * gap_size
            },
        };
        let phi = if display { 3.0 * theta } else { theta };
        (phi, phi)
    }
}

/// TeX's largest dimension, 16383.99998pt, in ten-point ems.
const MAX_RULE_EM: f64 = 1638.4;

/// TeXBook Rule 15: fraction layout. A zero rule thickness (θ = 0) takes
/// Rule 15c's barless shifts and gap; any other takes Rule 15d's, and a
/// negative one draws no rule.
#[inline(never)]
pub(super) fn layout_fraction(
    kind: FractionKind,
    num: &MathNode,
    den: &MathNode,
    thickness: Option<RuleThickness>,
    ctx: &LayoutCtx,
) -> LayoutBox {
    // Override context style for \dfrac (Display) and \tfrac (Inline)
    let override_ctx = kind.forced_style().map(|style| ctx.with_style(style));
    let ctx = override_ctx.as_ref().unwrap_or(ctx);

    // The unscripted integral's native glyph determines the numerator depth.
    let font_box = (matches!(kind, FractionKind::Display) || matches!(num, MathNode::Nary { op, sub: None, sup: None, .. } if metrics::is_integral(*op))).then(|| ctx.with_math_box());
    let ctx = font_box.as_ref().unwrap_or(ctx);
    let p = if ctx.font_math_box {
        TexParams::default()
    } else {
        ctx.params
    };
    let size = ctx.size();

    let num_style = if ctx.display_choice {
        ctx.style
    } else {
        ctx.style.fracnum()
    };
    let den_style = num_style.cramped();
    let num_ctx = ctx.with_style(num_style);
    let den_ctx = ctx.with_style(den_style);
    let mut num_box = layout_node(num, &num_ctx);
    let den_box = layout_node(den, &den_ctx);

    let continued = kind == FractionKind::Continued;
    if continued {
        num_box.height = num_box.height.max(CONTINUED_STRUT_HEIGHT * size);
        num_box.depth = num_box.depth.max(CONTINUED_STRUT_DEPTH * size);
    }

    let rule = Rule::new(kind, thickness, &p, size, ctx.style, ctx.size_scale);
    let bar_thickness = rule.thickness;

    // Shifts from axis (num3 used for no-bar fractions in non-display styles)
    let (num_shift, den_shift) = if ctx.branch_style().is_display() {
        (p.num1 * size, p.denom1 * size)
    } else if bar_thickness == 0.0 {
        (p.num3 * size, p.denom2 * size)
    } else {
        (p.num2 * size, p.denom2 * size)
    };

    // Ensure minimum clearance
    let axis = p.axis_height * size;
    let mut num_up = num_shift;
    let mut den_down = den_shift;

    let gap_size = if ctx.font_math_box {
        last_glyph_size(&den_box).unwrap_or(den_ctx.size())
    } else {
        size
    };
    if bar_thickness != 0.0 {
        // Clearance from bar: at least 3*bar_thickness in display, 1*bar_thickness otherwise
        let (num_min, den_min) =
            rule.clearance(ctx.branch_style().is_display(), &p, gap_size, size);

        let num_clearance = (num_up - num_box.depth) - (axis + bar_thickness / 2.0);
        if num_clearance < num_min {
            num_up += num_min - num_clearance;
        }

        let den_clearance = (axis - bar_thickness / 2.0) - (den_box.height - den_down);
        if den_clearance < den_min {
            den_down += den_min - den_clearance;
        }
    } else {
        // No bar: ensure gap between num bottom and den top
        let min_gap = if ctx.branch_style().is_display() {
            7.0 * p.rule_thickness * gap_size
        } else {
            3.0 * p.rule_thickness * gap_size
        };
        let gap = (num_up - num_box.depth) - (den_box.height - den_down);
        if gap < min_gap {
            let adjust = (min_gap - gap) / 2.0;
            num_up += adjust;
            den_down += adjust;
        }
    }

    let frac_width = num_box.width.max(den_box.width);
    // TeX's null delimiters, outside of the bar.
    // `amsmath` appends `\kern-\nulldelimiterspace` on the right of
    // `\cfrac`. Keep the ordinary left null-delimiter kern and remove only
    // the right one; half-padding on both sides shifts nested ink.
    let side_padding = NULL_DELIMITER_SPACE_EM * ctx.text_size();
    let right_padding = if continued { 0.0 } else { side_padding };
    let padded_frac_width = frac_width + side_padding + right_padding;
    let total_height = num_up + num_box.height;
    let total_depth = den_down + den_box.depth;

    // Center numerator and denominator within the padded width
    let num_dx = side_padding + (frac_width - num_box.width) / 2.0;
    let den_dx = side_padding + (frac_width - den_box.width) / 2.0;

    let mut children = vec![
        PositionedBox::new(num_dx, num_up, num_box),
        PositionedBox::new(den_dx, -den_down, den_box),
    ];

    // Add the fraction bar
    if bar_thickness > 0.0 {
        let bar = LayoutBox::rule(frac_width, bar_thickness);
        children.push(PositionedBox::new(side_padding, axis, bar));
    }

    LayoutBox {
        width: padded_frac_width,
        height: total_height,
        depth: total_depth,
        kind: BoxKind::VBox { children },
    }
}

#[inline(never)]
pub(super) fn layout_fraction_arena(
    ast: &AstArena,
    kind: FractionKind,
    num: NodeId,
    den: NodeId,
    thickness: Option<RuleThickness>,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    // Override context style for \dfrac (Display) and \tfrac (Inline)
    let override_ctx = kind.forced_style().map(|style| ctx.with_style(style));
    let ctx = override_ctx.as_ref().unwrap_or(ctx);

    // The unscripted integral's native glyph determines the numerator depth.
    let font_box = (matches!(kind, FractionKind::Display) || matches!(ast.node(num), CompactNode::Nary { op, sub, sup, .. } if sub.is_none() && sup.is_none() && metrics::is_integral(*op))).then(|| ctx.with_math_box());
    let ctx = font_box.as_ref().unwrap_or(ctx);
    let p = if ctx.font_math_box {
        TexParams::default()
    } else {
        ctx.params
    };
    let size = ctx.size();

    let num_style = if ctx.display_choice {
        ctx.style
    } else {
        ctx.style.fracnum()
    };
    let den_style = num_style.cramped();
    let num_ctx = ctx.with_style(num_style);
    let den_ctx = ctx.with_style(den_style);
    let num_id = layout_node_arena(ast, num, arena, &num_ctx);
    let den_id = layout_node_arena(ast, den, arena, &den_ctx);

    // Read dimensions before any further arena mutation
    let num_w = arena.get(num_id).width;
    let num_h = arena.get(num_id).height;
    let num_d = arena.get(num_id).depth;
    let den_w = arena.get(den_id).width;
    let den_h = arena.get(den_id).height;
    let den_d = arena.get(den_id).depth;

    let continued = kind == FractionKind::Continued;
    let num_h = if continued {
        num_h.max(CONTINUED_STRUT_HEIGHT * size)
    } else {
        num_h
    };
    let num_d = if continued {
        num_d.max(CONTINUED_STRUT_DEPTH * size)
    } else {
        num_d
    };

    let rule = Rule::new(kind, thickness, &p, size, ctx.style, ctx.size_scale);
    let bar_thickness = rule.thickness;

    let (num_shift, den_shift) = if ctx.branch_style().is_display() {
        (p.num1 * size, p.denom1 * size)
    } else if bar_thickness == 0.0 {
        (p.num3 * size, p.denom2 * size)
    } else {
        (p.num2 * size, p.denom2 * size)
    };

    let axis = p.axis_height * size;
    let mut num_up = num_shift;
    let mut den_down = den_shift;

    let gap_size = if ctx.font_math_box {
        last_glyph_size_arena(arena, den_id).unwrap_or(den_ctx.size())
    } else {
        size
    };
    if bar_thickness != 0.0 {
        let (num_min, den_min) =
            rule.clearance(ctx.branch_style().is_display(), &p, gap_size, size);

        let num_clearance = (num_up - num_d) - (axis + bar_thickness / 2.0);
        if num_clearance < num_min {
            num_up += num_min - num_clearance;
        }

        let den_clearance = (axis - bar_thickness / 2.0) - (den_h - den_down);
        if den_clearance < den_min {
            den_down += den_min - den_clearance;
        }
    } else {
        let min_gap = if ctx.branch_style().is_display() {
            7.0 * p.rule_thickness * gap_size
        } else {
            3.0 * p.rule_thickness * gap_size
        };
        let gap = (num_up - num_d) - (den_h - den_down);
        if gap < min_gap {
            let adjust = (min_gap - gap) / 2.0;
            num_up += adjust;
            den_down += adjust;
        }
    }

    let frac_width = num_w.max(den_w);
    let side_padding = NULL_DELIMITER_SPACE_EM * ctx.text_size();
    let right_padding = if continued { 0.0 } else { side_padding };
    let padded_frac_width = frac_width + side_padding + right_padding;
    let total_height = num_up + num_h;
    let total_depth = den_down + den_d;

    let num_dx = side_padding + (frac_width - num_w) / 2.0;
    let den_dx = side_padding + (frac_width - den_w) / 2.0;

    let children_start = arena.begin_children();
    arena.push_child(ArenaPositionedBox {
        dx: num_dx,
        dy: num_up,
        id: num_id,
    });
    arena.push_child(ArenaPositionedBox {
        dx: den_dx,
        dy: -den_down,
        id: den_id,
    });

    if bar_thickness > 0.0 {
        let bar_id = arena.alloc(ArenaLayoutBox::rule(frac_width, bar_thickness));
        arena.push_child(ArenaPositionedBox {
            dx: side_padding,
            dy: axis,
            id: bar_id,
        });
    }

    let children = arena.finish_children(children_start);

    arena.alloc(ArenaLayoutBox {
        width: padded_frac_width,
        height: total_height,
        depth: total_depth,
        kind: ArenaBoxKind::VBox { children },
    })
}

// ── Remaining arena layout functions ─────────────────────────────────

// XeTeX reads OpenType gap constants from the last font in the denominator.
// In a nested fraction this can be the scriptscript design.
fn last_glyph_size(layout: &LayoutBox) -> Option<f64> {
    match &layout.kind {
        BoxKind::Glyph { size, .. } | BoxKind::TextRun { size, .. } => Some(*size),
        BoxKind::HBox { children } | BoxKind::VBox { children } => children
            .iter()
            .rev()
            .find_map(|child| last_glyph_size(&child.layout)),
        BoxKind::Color { child, .. }
        | BoxKind::Boxed { child, .. }
        | BoxKind::Reflected { child } => last_glyph_size(&child.layout),
        _ => None,
    }
}

fn last_glyph_size_arena(arena: &LayoutArena, id: LayoutBoxId) -> Option<f64> {
    match arena.get(id).kind {
        ArenaBoxKind::Glyph { size, .. } | ArenaBoxKind::TextRun { size, .. } => Some(size),
        ArenaBoxKind::HBox { children } | ArenaBoxKind::VBox { children } => arena
            .children(children)
            .iter()
            .rev()
            .find_map(|child| last_glyph_size_arena(arena, child.id)),
        ArenaBoxKind::Color { child, .. }
        | ArenaBoxKind::Boxed { child, .. }
        | ArenaBoxKind::Reflected { child } => last_glyph_size_arena(arena, child),
        _ => None,
    }
}
