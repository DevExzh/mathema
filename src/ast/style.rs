//! TeX math style system with 8 styles and transition rules.

/// One of TeX's eight math styles (display/text/script/scriptscript, each with a
/// cramped variant) that controls sizing and layout of sub-expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MathStyle {
    /// Display style (`\displaystyle`), used for standalone equations.
    Display,
    /// Cramped display style (e.g. under a radical).
    DisplayCramped,
    /// Text style (`\textstyle`), used for inline math.
    Text,
    /// Cramped text style.
    TextCramped,
    /// Script style (`\scriptstyle`), used for first-level scripts.
    Script,
    /// Cramped script style.
    ScriptCramped,
    /// Script-script style (`\scriptscriptstyle`), used for nested scripts.
    ScriptScript,
    /// Cramped script-script style.
    ScriptScriptCramped,
}

impl From<super::DisplayStyle> for MathStyle {
    fn from(style: super::DisplayStyle) -> Self {
        match style {
            super::DisplayStyle::Block => Self::Display,
            super::DisplayStyle::Inline => Self::Text,
        }
    }
}

impl super::FractionKind {
    /// The style forced by this fraction, before deriving its numerator and denominator styles.
    pub(crate) fn forced_style(self) -> Option<MathStyle> {
        match self {
            Self::Display | Self::Continued => Some(MathStyle::Display),
            Self::Inline => Some(MathStyle::Text),
            _ => None,
        }
    }
}

impl MathStyle {
    /// A style marker for `displaystyle=true` at script optical size.
    pub(crate) const DISPLAY_AT_SCRIPT: u8 = 4;
    /// A style marker for `displaystyle=true` at scriptscript optical size.
    pub(crate) const DISPLAY_AT_SCRIPTSCRIPT: u8 = 5;

    pub(crate) fn from_switch(value: u8) -> Self {
        match value {
            0 => Self::Display,
            1 => Self::Text,
            2 => Self::Script,
            3 => Self::ScriptScript,
            Self::DISPLAY_AT_SCRIPT => Self::Script,
            _ => Self::ScriptScript,
        }
    }

    /// Whether a compact style marker selects the display branch while keeping
    /// the script-level optical size.
    pub(crate) fn marker_is_display(value: u8) -> bool {
        matches!(
            value,
            Self::DISPLAY_AT_SCRIPT | Self::DISPLAY_AT_SCRIPTSCRIPT
        )
    }

    /// Math layout and branch choice use display style for mixed MathML
    /// markers. Their optical size is carried separately by the renderer.
    pub(crate) fn branch_from_switch(marker: u8) -> Self {
        if Self::marker_is_display(marker) {
            Self::Display
        } else {
            Self::from_switch(marker)
        }
    }

    /// Select a TeX mathchoice branch. Cramped styles select the same branch
    /// as their uncramped counterparts.
    pub(crate) fn choose<T>(self, display: T, text: T, script: T, scriptscript: T) -> T {
        match self {
            Self::Display | Self::DisplayCramped => display,
            Self::Text | Self::TextCramped => text,
            Self::Script | Self::ScriptCramped => script,
            Self::ScriptScript | Self::ScriptScriptCramped => scriptscript,
        }
    }

    /// Style for superscripts (TeXBook: D→S, T→S, S→SS, SS→SS; cramped stays cramped).
    #[must_use]
    #[inline]
    pub fn sup(self) -> Self {
        match self {
            Self::Display | Self::Text => Self::Script,
            Self::DisplayCramped | Self::TextCramped => Self::ScriptCramped,
            Self::Script | Self::ScriptScript => Self::ScriptScript,
            Self::ScriptCramped | Self::ScriptScriptCramped => Self::ScriptScriptCramped,
        }
    }

    /// Style for subscripts (always cramped version of sup style).
    #[must_use]
    #[inline]
    pub fn sub(self) -> Self {
        self.sup().cramped()
    }

    /// Style for fraction numerator (D→T, T→S, S→SS, SS→SS).
    #[must_use]
    #[inline]
    pub fn fracnum(self) -> Self {
        match self {
            Self::Display => Self::Text,
            Self::DisplayCramped => Self::TextCramped,
            Self::Text => Self::Script,
            Self::TextCramped => Self::ScriptCramped,
            Self::Script | Self::ScriptScript => Self::ScriptScript,
            Self::ScriptCramped | Self::ScriptScriptCramped => Self::ScriptScriptCramped,
        }
    }

    /// Style for fraction denominator (always cramped version of fracnum).
    #[must_use]
    #[inline]
    pub fn fracden(self) -> Self {
        self.fracnum().cramped()
    }

    /// Cramped version of this style.
    #[must_use]
    #[inline]
    pub fn cramped(self) -> Self {
        match self {
            Self::Display | Self::DisplayCramped => Self::DisplayCramped,
            Self::Text | Self::TextCramped => Self::TextCramped,
            Self::Script | Self::ScriptCramped => Self::ScriptCramped,
            Self::ScriptScript | Self::ScriptScriptCramped => Self::ScriptScriptCramped,
        }
    }

    /// Return `true` if this is a cramped style.
    #[must_use]
    #[inline]
    pub fn is_cramped(self) -> bool {
        matches!(
            self,
            Self::DisplayCramped
                | Self::TextCramped
                | Self::ScriptCramped
                | Self::ScriptScriptCramped
        )
    }

    /// Return `true` if this is a display style (cramped or not).
    #[must_use]
    #[inline]
    pub fn is_display(self) -> bool {
        matches!(self, Self::Display | Self::DisplayCramped)
    }

    /// Font size multiplier relative to base size.
    /// Display/Text = 1.0, Script = 0.7, ScriptScript = 0.5
    #[must_use]
    #[inline]
    pub fn size_multiplier(self) -> f64 {
        match self {
            Self::Display | Self::DisplayCramped | Self::Text | Self::TextCramped => 1.0,
            Self::Script | Self::ScriptCramped => 0.7,
            Self::ScriptScript | Self::ScriptScriptCramped => 0.5,
        }
    }

    /// Size class index for style-dependent TeX parameters.
    /// 0 = text/display (cmsy10), 1 = script (cmsy7), 2 = scriptscript (cmsy5).
    #[must_use]
    #[inline]
    pub fn size_class(self) -> usize {
        match self {
            Self::Display | Self::DisplayCramped | Self::Text | Self::TextCramped => 0,
            Self::Script | Self::ScriptCramped => 1,
            Self::ScriptScript | Self::ScriptScriptCramped => 2,
        }
    }
}

/// CSS ems scale with the local font. A TeX em uses the text font, and
/// 18mu is the current math symbol font's quad (TeX font dimension 6).
pub(crate) fn local_space_width(
    width: super::Rational,
    basis: Option<super::SpaceBasis>,
    style: MathStyle,
) -> super::Rational {
    use super::SpaceBasis::{MathMu, Physical, TextEm};
    match (basis, style.size_class()) {
        (Some(TextEm | Physical), 1) => width.scaled_by(10, 7),
        (Some(TextEm | Physical), 2) => width.scaled_by(2, 1),
        (Some(MathMu), 1) => width.scaled_by(1171, 1000),
        (Some(MathMu), 2) => width.scaled_by(1472, 1000),
        _ => width,
    }
}

/// An absolute TeX length keeps its nominal width through a font-size switch.
#[cfg(feature = "render")]
pub(crate) fn space_width_in_em(
    width: super::Rational,
    basis: Option<super::SpaceBasis>,
    style: MathStyle,
    size_scale: f64,
) -> f64 {
    match basis {
        Some(super::SpaceBasis::Physical) => width.as_f64(),
        Some(super::SpaceBasis::TextEm) => width.as_f64() * size_scale,
        _ => local_space_width(width, basis, style).as_f64() * style.size_multiplier() * size_scale,
    }
}

/// [`space_width_in_em`] of a width in floating point, for lengths whose
/// unit conversion need not stay exact.
#[cfg(feature = "render")]
pub(crate) fn space_width_in_em_f64(
    width: f64,
    basis: super::SpaceBasis,
    style: MathStyle,
    size_scale: f64,
) -> f64 {
    match basis {
        super::SpaceBasis::Physical => width,
        super::SpaceBasis::TextEm => width * size_scale,
        super::SpaceBasis::MathMu => {
            let quad = match style.size_class() {
                1 => 1.171,
                2 => 1.472,
                _ => 1.0,
            };
            width * quad * style.size_multiplier() * size_scale
        },
    }
}

/// The style of every fraction of a tree, by TeX's rules, and the
/// text-size declaration in force there (`\tiny` 0 … `\Huge` 9, normal 4):
/// what a writer needs to spell a rule thickness whose meaning depends on
/// them. The common constructs are followed (style and size switches in a
/// row, scripts, limits, fractions, radical indices, array cells, which
/// start in text style); any other node keeps the style and size around it.
/// The index of `\normalsize` among the text-size declarations.
const NORMAL_SIZE: u8 = 4;

pub(crate) fn fraction_styles(
    arena: &super::arena::AstArena,
    roots: super::compact::NodeSpan,
    display: super::DisplayStyle,
) -> std::collections::HashMap<super::compact::NodeId, (MathStyle, u8)> {
    use super::compact::{CompactNode, NodeId};
    let start = if display == super::DisplayStyle::Block {
        MathStyle::Display
    } else {
        MathStyle::Text
    };
    let mut styles = std::collections::HashMap::new();
    let mut stack: Vec<(NodeId, MathStyle, u8)> = Vec::new();
    let push_row = |stack: &mut Vec<(NodeId, MathStyle, u8)>,
                    ids: &[NodeId],
                    mut style: MathStyle,
                    mut size: u8| {
        let mut row = Vec::with_capacity(ids.len());
        for &id in ids {
            match *arena.node(id) {
                CompactNode::StyleSwitch(marker) => style = MathStyle::from_switch(marker),
                CompactNode::SizeScale(index) => size = index,
                _ => {},
            }
            row.push((id, style, size));
        }
        stack.extend(row.into_iter().rev());
    };
    push_row(&mut stack, arena.children(roots), start, NORMAL_SIZE);
    while let Some((id, style, size)) = stack.pop() {
        if !id.is_some() {
            continue;
        }
        let script = style.sup();
        match *arena.node(id) {
            CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                push_row(&mut stack, arena.children(span), style, size);
            },
            CompactNode::Fraction { kind, num, den, .. } => {
                // A forced style (`\genfrac`'s fourth argument) applies to
                // the rule as well as the parts.
                let style = kind.forced_style().unwrap_or(style);
                styles.insert(id, (style, size));
                stack.push((den, style.fracden(), size));
                stack.push((num, style.fracnum(), size));
            },
            CompactNode::Subscript { base, sub } => {
                stack.extend([(sub, style.sub(), size), (base, style, size)]);
            },
            CompactNode::Superscript { base, sup } => {
                stack.extend([(sup, script, size), (base, style, size)]);
            },
            CompactNode::SubSup { base, sub, sup } => {
                stack.extend([
                    (sup, script, size),
                    (sub, style.sub(), size),
                    (base, style, size),
                ]);
            },
            CompactNode::PreScripts {
                base,
                pre_sub,
                pre_sup,
                ..
            } => {
                stack.extend([
                    (pre_sup, script, size),
                    (pre_sub, style.sub(), size),
                    (base, style, size),
                ]);
            },
            CompactNode::Overscript { base, over, .. } => {
                stack.extend([(over, script, size), (base, style, size)]);
            },
            CompactNode::Underscript { base, under, .. } => {
                stack.extend([(under, style.sub(), size), (base, style, size)]);
            },
            CompactNode::UnderOver {
                base, under, over, ..
            } => {
                stack.extend([
                    (over, script, size),
                    (under, style.sub(), size),
                    (base, style, size),
                ]);
            },
            CompactNode::Root { index, radicand } => {
                stack.extend([
                    (radicand, style, size),
                    (index, MathStyle::ScriptScript, size),
                ]);
            },
            CompactNode::Nary { sub, sup, body, .. } => {
                stack.extend([
                    (body, style, size),
                    (sup, script, size),
                    (sub, style.sub(), size),
                ]);
            },
            CompactNode::Array { .. } => {
                for child in super::compact_children(arena, arena.node(id))
                    .into_iter()
                    .rev()
                {
                    stack.push((child, MathStyle::Text, size));
                }
            },
            ref node => {
                for child in super::compact_children(arena, node).into_iter().rev() {
                    stack.push((child, style, size));
                }
            },
        }
    }
    styles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sup_transitions() {
        assert_eq!(MathStyle::Display.sup(), MathStyle::Script);
        assert_eq!(MathStyle::Text.sup(), MathStyle::Script);
        assert_eq!(MathStyle::Script.sup(), MathStyle::ScriptScript);
        assert_eq!(MathStyle::ScriptScript.sup(), MathStyle::ScriptScript);
        assert_eq!(MathStyle::DisplayCramped.sup(), MathStyle::ScriptCramped);
    }

    #[test]
    fn sub_is_cramped_sup() {
        assert_eq!(MathStyle::Display.sub(), MathStyle::ScriptCramped);
        assert_eq!(MathStyle::Text.sub(), MathStyle::ScriptCramped);
        assert_eq!(MathStyle::Script.sub(), MathStyle::ScriptScriptCramped);
    }

    #[test]
    fn fracnum_transitions() {
        assert_eq!(MathStyle::Display.fracnum(), MathStyle::Text);
        assert_eq!(MathStyle::Text.fracnum(), MathStyle::Script);
        assert_eq!(MathStyle::Script.fracnum(), MathStyle::ScriptScript);
    }

    #[test]
    fn fracden_is_cramped_fracnum() {
        assert_eq!(MathStyle::Display.fracden(), MathStyle::TextCramped);
        assert_eq!(MathStyle::Text.fracden(), MathStyle::ScriptCramped);
    }

    #[test]
    fn cramped_idempotent() {
        assert_eq!(
            MathStyle::DisplayCramped.cramped(),
            MathStyle::DisplayCramped
        );
        assert_eq!(MathStyle::Display.cramped(), MathStyle::DisplayCramped);
    }

    #[test]
    fn size_multipliers() {
        assert_eq!(MathStyle::Display.size_multiplier(), 1.0);
        assert_eq!(MathStyle::Text.size_multiplier(), 1.0);
        assert_eq!(MathStyle::Script.size_multiplier(), 0.7);
        assert_eq!(MathStyle::ScriptScript.size_multiplier(), 0.5);
    }

    #[test]
    fn is_display_flags() {
        assert!(MathStyle::Display.is_display());
        assert!(MathStyle::DisplayCramped.is_display());
        assert!(!MathStyle::Text.is_display());
        assert!(!MathStyle::Script.is_display());
    }
}
