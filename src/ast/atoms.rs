//! TeX's atom classes and the spacing between them (TeXBook p. 170 and
//! Chapter 26), for the compact tree. The renderer spaces atoms with these,
//! and normalization opens a group only of ordinary atoms.

use crate::ast::arena::AstArena;
use crate::ast::compact::{CompactNode, NodeId};
use crate::ast::style::MathStyle;
use crate::ast::{MathAtomType, SymbolKind};

/// The stretchy mark a symbol over or under a node stands for, if it is one.
pub(crate) fn canonical_stretchy_overunder(sym: &str) -> Option<&'static str> {
    Some(match sym {
        "\u{23DE}" | "\u{FE37}" => "\u{23DE}",
        "\u{23DF}" | "\u{FE38}" => "\u{23DF}",
        "\u{23B4}" => "\u{23B4}",
        "\u{23B5}" => "\u{23B5}",
        "\u{203E}" => "\u{203E}",
        _ => return None,
    })
}

/// TeX atom types for spacing classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AtomType {
    /// Ordinary atom (e.g. a variable or number).
    Ord,
    /// Large operator (e.g. summation, integral).
    Op,
    /// Binary operator (e.g. `+`, `-`).
    Bin,
    /// Relation (e.g. `=`, `<`).
    Rel,
    /// Opening delimiter (e.g. `(`).
    Open,
    /// Closing delimiter (e.g. `)`).
    Close,
    /// Punctuation (e.g. `,`).
    Punct,
    /// Inner atom (e.g. fractions, fenced groups).
    Inner,
}

/// The atom of a symbol. `\ldots`, `\cdots` and `\ddots` are inner atoms.
pub(crate) fn symbol_atom(kind: SymbolKind, text: &str) -> AtomType {
    match kind {
        SymbolKind::Ordinary if matches!(text, "…" | "⋯" | "⋱" | "⋰") => AtomType::Inner,
        // amsmath's `\colon` has its own space around an ordinary colon.
        SymbolKind::Punctuation if text == ":" => AtomType::Ord,
        // TeX's math codes of these are closing ones.
        SymbolKind::Ordinary if matches!(text, "!" | "?") => AtomType::Close,
        SymbolKind::Ordinary | SymbolKind::Alphabetic | SymbolKind::Fence => AtomType::Ord,
        SymbolKind::LargeOp => AtomType::Op,
        SymbolKind::BinaryOp => AtomType::Bin,
        SymbolKind::Relation => AtomType::Rel,
        SymbolKind::Open => AtomType::Open,
        SymbolKind::Close => AtomType::Close,
        SymbolKind::Punctuation => AtomType::Punct,
    }
}

/// The atom of an accented node: `\underbrace`, `\overbracket` and the like
/// are operators.
pub(crate) fn accent_atom(accent: char) -> AtomType {
    match accent {
        '⏞' | '⏟' | '⎴' | '⎵' => AtomType::Op,
        _ => AtomType::Ord,
    }
}

/// The atom of a node with the mark `node` over or under it, `\underbrace` or
/// `\overline`, unless it is a label.
pub(crate) fn mark_atom(text: &str) -> Option<AtomType> {
    canonical_stretchy_overunder(text)
        .and_then(|mark| mark.chars().next())
        .map(accent_atom)
}

/// Whether TeX sets `atoms`, a list of its own (the content of a class atom
/// such as `\mathrel{…}`), without space anywhere: once Rules 5 and 6 have
/// made the binary atoms that may be ordinary, none is left, and no two
/// neighbours are spaced in any style. Such a list looks like its glyphs
/// set side by side, as one MathML `<mo>` of them is.
pub(crate) fn is_unspaced_list(atoms: &[AtomType]) -> bool {
    use AtomType::{Bin, Close, Inner, Op, Open, Ord, Punct, Rel};
    let mut prev: Option<AtomType> = None;
    for (i, &atom) in atoms.iter().enumerate() {
        let atom = if atom == Bin {
            let next = atoms.get(i + 1).copied();
            // A binary atom left as one is spaced on both sides.
            if !matches!(prev, None | Some(Bin | Op | Rel | Open | Punct))
                && !matches!(next, None | Some(Rel | Close | Punct))
            {
                return false;
            }
            Ord
        } else {
            atom
        };
        let unspaced = match (prev, atom) {
            (None, _) => true,
            (_, Op | Inner | Bin) | (Some(Op | Inner | Punct | Bin), _) => false,
            (Some(Open), _) => true,
            (Some(Ord | Close), right) => matches!(right, Ord | Open | Close | Punct),
            (Some(Rel), right) => matches!(right, Rel | Close | Punct),
        };
        if !unspaced {
            return false;
        }
        prev = Some(atom);
    }
    true
}

#[inline]
pub(crate) fn is_invisible(text: &str) -> bool {
    // U+2061 to U+2064 alone.
    matches!(text.as_bytes(), [0xE2, 0x81, 0xA1..=0xA4])
}

/// Compact-AST version of `is_space`.
pub(crate) fn is_space_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Space(_) => true,
        // An empty row is nothing (`\relax`); `{}` is an ordinary atom.
        CompactNode::Row(span) => span.is_empty(),
        CompactNode::Symbol(_, text) => is_invisible(arena.str_val(text)),
        _ => false,
    }
}

/// Compact-AST version of `first_atom`.
#[cfg(feature = "render")]
pub(crate) fn first_atom_c(arena: &AstArena, ids: &[NodeId], style: MathStyle) -> AtomType {
    let atom = classify_node_c_in(arena, ids[0], style);
    if atom != AtomType::Bin {
        return atom;
    }
    let next = ids[1..].iter().find(|&&id| {
        !is_space_c(arena, id)
            && !matches!(
                arena.node(id),
                CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_)
            )
    });
    bin_before(next.map(|&id| classify_node_c_in(arena, id, style)))
}

#[cfg(feature = "render")]
/// What a binary operator is before `next`.
pub(crate) fn bin_before(next: Option<AtomType>) -> AtomType {
    match next {
        None | Some(AtomType::Rel | AtomType::Close | AtomType::Punct) => AtomType::Ord,
        Some(_) => AtomType::Bin,
    }
}

#[cfg(feature = "render")]
/// Compact-AST version of `right_atom`.
pub(crate) fn right_atom_c(
    arena: &AstArena,
    id: NodeId,
    atom: AtomType,
    style: MathStyle,
) -> AtomType {
    let (mut id, mut atom) = (id, atom);
    while let CompactNode::Nary { body, .. } = *arena.node(id) {
        let Some(next) = nary_body_atom_c(arena, body, style) else {
            break;
        };
        (id, atom) = (body, next);
    }
    atom
}

#[cfg(feature = "render")]
/// Compact-AST version of `nary_body_atom`.
pub(crate) fn nary_body_atom_c(
    arena: &AstArena,
    body: NodeId,
    style: MathStyle,
) -> Option<AtomType> {
    if is_space_c(arena, body)
        || matches!(*arena.node(body), CompactNode::Row(span) if span.is_empty())
    {
        return None;
    }
    adjust_bin_context(
        Some(AtomType::Op),
        Some(classify_node_c_in(arena, body, style)),
    )
    .1
}

/// A label on a curly brace, excluding a second decoration and wide brackets.
/// amsmath's \overset and \underset make an ordinary atom on either side.
pub(crate) fn brace_label(arena: &AstArena, stack: NodeId) -> bool {
    let (CompactNode::Underscript { base, .. } | CompactNode::Overscript { base, .. }) =
        *arena.node(stack)
    else {
        return false;
    };
    matches!(
        arena.node(base),
        CompactNode::Overscript { .. }
            | CompactNode::Underscript { .. }
            | CompactNode::Accent {
                accent: '⏞' | '⏟',
                ..
            }
    ) && crate::ast::brace_side(arena, base).is_some()
        && crate::ast::stack_decoration(arena, stack).is_none()
}

/// Heap counterpart of [`brace_label`].
pub(crate) fn brace_label_math(stack: &crate::ast::MathNode) -> bool {
    use crate::ast::MathNode;
    let (MathNode::Underscript { base, .. } | MathNode::Overscript { base, .. }) = stack else {
        return false;
    };
    matches!(
        &**base,
        MathNode::Overscript { .. }
            | MathNode::Underscript { .. }
            | MathNode::Accent {
                accent: '⏞' | '⏟',
                ..
            }
    ) && crate::ast::brace_side_math(base).is_some()
        && crate::ast::stack_decoration_math(stack).is_none()
}

/// The LaTeX writer spells an opposite-side label as \underset or \overset
/// even for an ungrouped limit. On the brace side it writes a limit.
pub(crate) fn opposite_brace_label(arena: &AstArena, stack: NodeId) -> bool {
    use crate::ast::AccentPosition;
    let (base, opposite) = match *arena.node(stack) {
        CompactNode::Underscript { base, .. } => (base, AccentPosition::Above),
        CompactNode::Overscript { base, .. } => (base, AccentPosition::Below),
        _ => return false,
    };
    brace_label(arena, stack) && crate::ast::brace_side(arena, base) == Some(opposite)
}

/// An enclosing class or box already groups a labelled brace.
pub(crate) fn ungroup_brace_label(arena: &AstArena, id: NodeId) -> NodeId {
    match *arena.node(id) {
        CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } if arena.attrs(id).is_none() && brace_label(arena, content) => content,
        _ => id,
    }
}

/// Whether scripts on `base` are written on a group around it, which TeX
/// sets as an ordinary atom: a stack that is an operator with limits, whose
/// scripts would be limits too (`{\overset{a}{\underbrace{x}}}^{2}`), and
/// leading scripts (`{{}_{1}\sum}^{2}`), and an n-ary operator, with its
/// body or not (`{\sum x}^{2}`, `{\int}_{a}`). A stack on a relation or binary
/// operator takes scripts as it is (`\overset{a}{=}^{2}`), and so does a
/// horizontal brace, an operator that takes them beside it with `\nolimits`
/// (`\mathop{\overbrace{x}}\nolimits_{2}`, see [`crate::ast::brace_side`]).
/// The LaTeX writer braces such a base, and the classifiers give the scripted
/// node the class of that group, so the renderer, MathML and LaTeX agree.
pub(crate) fn scripts_group_their_base(arena: &AstArena, base: NodeId) -> bool {
    matches!(
        arena.node(base),
        CompactNode::PreScripts { .. } | CompactNode::Nary { .. }
    ) || stack_class(arena, base, 0)
        .is_some_and(|class| !matches!(class, AtomType::Rel | AtomType::Bin))
}

// Script grouping tests a stack's class in text style. Reuse the answer
// when classifying in that style too. Otherwise a linear chain alternating
// scripts and stacks over a relation would visit its base twice per pair.
fn stack_class(arena: &AstArena, base: NodeId, depth: usize) -> Option<AtomType> {
    match *arena.node(base) {
        CompactNode::Overscript { .. }
        | CompactNode::Underscript { .. }
        | CompactNode::UnderOver { .. }
            if crate::ast::brace_side(arena, base).is_none() =>
        {
            Some(classify_node_c_depth(arena, base, MathStyle::Text, depth))
        },
        _ => None,
    }
}

/// Whether braces around `id` alone change how TeX spaces it: a group is an
/// ordinary atom, and `id` is an atom of another class that is written
/// without braces of its own (an operator, a relation, a `\left`…`\right`
/// pair, scripts on one, leading ones too). The LaTeX reader reads such a
/// group as `MathAtom { Ord, id }`. A generalized fraction is a group in LaTeX already
/// (`\binom`), as are rows, fonts and colours, which are written in braces.
pub(crate) fn braces_make_ordinary(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Fenced { content, .. } => !matches!(
            *arena.children(content),
            [only] if matches!(
                *arena.node(only),
                CompactNode::Fraction {
                    kind: crate::ast::FractionKind::Delimited | crate::ast::FractionKind::NoBar,
                    ..
                }
            )
        ),
        // A group around an n-ary operator and its body under
        // scripts (`{\int x}^{2}`) is already an ordinary atom.
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
            if matches!(*arena.node(base), CompactNode::Nary { .. }) =>
        {
            false
        },
        CompactNode::Nary { .. }
        | CompactNode::Operator { .. }
        | CompactNode::StructuredOperator { .. }
        | CompactNode::Symbol(..)
        | CompactNode::Subscript { .. }
        | CompactNode::Superscript { .. }
        | CompactNode::SubSup { .. }
        | CompactNode::Overscript { .. }
        | CompactNode::Underscript { .. }
        | CompactNode::UnderOver { .. }
        | CompactNode::Accent { .. }
        | CompactNode::PreScripts { .. }
        | CompactNode::MathAtom { .. } => {
            classify_node_c_in(arena, id, MathStyle::Text) != AtomType::Ord
        },
        _ => false,
    }
}

/// Whether braces around `id`, as the LaTeX writer spells it, make an
/// ordinary atom of it as the LaTeX reader reads that spelling
/// (`braces_make_ordinary`). Leading scripts are written on an empty group
/// (`{}_{1}-`), which the reader reads as an empty ordinary atom before
/// their base until normalization joins them: an atom whose class is that
/// of leading scripts' base (`\mathbf{{}_{1}-}_{1}`,
/// `\overset{}{{}_{1}-}^{2}`) begins with an ordinary atom where the reader
/// judges braces, and a group around it changes no class it sees. The
/// writer writes an ordinary atom of one as `\mathord{…}`, which TeX sets
/// as the same ordinary atom. Leading scripts alone in a group stay that
/// group (`a{{}^{2}+}b`, see `normalize::group_edges_keep_class`).
pub(crate) fn written_braces_make_ordinary(arena: &AstArena, id: NodeId) -> bool {
    braces_make_ordinary(arena, id)
        && (matches!(*arena.node(id), CompactNode::PreScripts { .. })
            || !class_from_leading_scripts(arena, id))
}

/// Whether the class `classify_node_c_in` gives `id` is that of the base of
/// leading scripts: the node it follows to find the class is a `PreScripts`.
fn class_from_leading_scripts(arena: &AstArena, mut id: NodeId) -> bool {
    for _ in 0..=crate::ast::MAX_AST_DEPTH {
        id = match *arena.node(id) {
            CompactNode::PreScripts { .. } => return true,
            CompactNode::Subscript { base, .. }
            | CompactNode::Superscript { base, .. }
            | CompactNode::SubSup { base, .. } => {
                if is_nary_with_body(arena, base) || scripts_group_their_base(arena, base) {
                    return false;
                }
                base
            },
            CompactNode::Overscript {
                base, over: mark, ..
            }
            | CompactNode::Underscript {
                base, under: mark, ..
            } => {
                if let CompactNode::Symbol(_, sid) = *arena.node(mark)
                    && mark_atom(arena.str_val(sid)).is_some()
                {
                    return false;
                }
                base
            },
            CompactNode::UnderOver { base, .. } => base,
            CompactNode::AlignedCell { content, .. }
            | CompactNode::SpannedCell { content, .. }
            | CompactNode::Cancel { content, .. }
            | CompactNode::RaiseBox { content, .. }
            | CompactNode::Color { content, .. } => content,
            CompactNode::Styled(_, span) => match arena.children(span).first() {
                Some(&first) => first,
                None => return false,
            },
            _ => return false,
        };
    }
    false
}

/// Whether `id`, as the body of a large operator, is an atom whose class a
/// group around it would change: glue, a named operator, a relation,
/// punctuation, a delimiter, an inner atom, another operator with its body
/// (`\sum\to`, `\sum\,`, `\sum\max`, `\sum\mathclose{a}`,
/// `\sum\left(x\right)`, `\sum\int x`), and scripts on one (`\sum )^{+}`).
/// A binary atom is ordinary after the operator either way, and a large
/// operator symbol is read as an operator taking the next atom.
pub(crate) fn body_keeps_class(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Space(_)
        | CompactNode::Operator { .. }
        | CompactNode::StructuredOperator { .. } => true,
        // One with a body of its own; alone, it would take the next atom.
        CompactNode::Nary { .. } => is_nary_with_body(arena, id),
        CompactNode::Fenced { .. } => braces_make_ordinary(arena, id),
        // Scripts keep their base's class, unless it is an operator with its
        // body, a group under them.
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => {
            !matches!(
                *arena.node(base),
                CompactNode::Nary { .. } | CompactNode::Space(_)
            ) && body_keeps_class(arena, base)
        },
        CompactNode::Symbol(SymbolKind::LargeOp | SymbolKind::BinaryOp, _) => false,
        // `\idotsint` is an operator that takes no body.
        CompactNode::Row(span) => {
            crate::ast::normalize::is_idotsint_ids(arena, arena.children(span))
        },
        // amsmath's `\colon` begins with a punctuation atom.
        CompactNode::Symbol(SymbolKind::Punctuation, sid) if arena.str_val(sid) == ":" => true,
        CompactNode::Symbol(kind, sid) => !matches!(
            symbol_atom(kind, arena.str_val(sid)),
            AtomType::Ord | AtomType::Bin | AtomType::Op
        ),
        CompactNode::MathAtom { atom_type, .. } => {
            !matches!(atom_type, MathAtomType::Ord | MathAtomType::Bin)
        },
        _ => false,
    }
}

/// Whether a brace group around `base` with scripts after it is read as those
/// scripts on `base`, not on an ordinary atom of it: the LaTeX writer braces a
/// scripted atom (`{\bmod^{2}}^{\prime}`) and an n-ary operator with its body
/// (`{\sum x}^{2}`) under scripts, so those spellings stay what they were. It
/// writes an ordinary atom of one under scripts in two groups
/// (`{{\leq_{1}}}_{2}`), which the reader takes as that atom.
pub(crate) fn braced_base_takes_scripts(arena: &AstArena, base: NodeId) -> bool {
    match *arena.node(base) {
        CompactNode::Subscript { .. }
        | CompactNode::Superscript { .. }
        | CompactNode::SubSup { .. } => true,
        _ => is_nary_with_body(arena, base),
    }
}

/// Whether an operator's body that is one group (`\sum{\to}`,
/// `\int{\overbrace{x}}`) is an ordinary atom of what the group holds, as
/// TeX sets a group: the LaTeX reader reads it so, and the writer writes such
/// a body without braces. A sign in a group stays the body itself
/// (`\sum{=}`, which `body_keeps_class` may still make ordinary), and so does
/// an operator alone in one, which the group keeps from taking what follows
/// (`\int{\sum}x`).
pub(crate) fn braced_body_is_ordinary(arena: &AstArena, body: NodeId) -> bool {
    body_keeps_class(arena, body)
        || (braces_make_ordinary(arena, body)
            && !matches!(
                *arena.node(body),
                CompactNode::Symbol(..) | CompactNode::Nary { .. }
            ))
}

/// Whether `id` is an n-ary operator holding a body, which LaTeX writes as a
/// group under scripts.
pub(crate) fn is_nary_with_body(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Nary { body, .. } => {
            body.is_some()
                && !matches!(*arena.node(body), CompactNode::Row(span) if span.is_empty())
        },
        _ => false,
    }
}

pub(crate) fn classify_node_c_in(arena: &AstArena, id: NodeId, style: MathStyle) -> AtomType {
    classify_node_c_depth(arena, id, style, 0)
}

pub(crate) fn classify_node_c_depth(
    arena: &AstArena,
    id: NodeId,
    style: MathStyle,
    depth: usize,
) -> AtomType {
    if depth > crate::ast::MAX_AST_DEPTH {
        return AtomType::Ord;
    }
    match *arena.node(id) {
        CompactNode::Number(_) => AtomType::Ord,
        CompactNode::Identifier(_) => AtomType::Ord,
        CompactNode::Operator { .. } | CompactNode::StructuredOperator { .. } => AtomType::Op,
        CompactNode::Symbol(kind, sid) => symbol_atom(kind, arena.str_val(sid)),
        CompactNode::Text(..) | CompactNode::UndefinedCommand { .. } => AtomType::Ord,
        CompactNode::Space(_) => AtomType::Ord,
        // The canonical \idotsint row acts as a single operator.
        CompactNode::Row(span)
            if crate::ast::normalize::is_idotsint_ids(arena, arena.children(span)) =>
        {
            AtomType::Op
        },
        // A group is ordinary, and LaTeX's `\frac` and `\boxed` are groups.
        CompactNode::Row(_) | CompactNode::Fraction { .. } => AtomType::Ord,
        CompactNode::Boxed { .. } | CompactNode::Actuarial { .. } => AtomType::Ord,
        CompactNode::Fenced { .. } => AtomType::Inner,
        CompactNode::Sqrt(_) | CompactNode::Root { .. } => AtomType::Ord,
        CompactNode::Nary { .. } => AtomType::Op,
        // Scripts on an operator with its body script a group, `{\sum x}^2`,
        // and so do scripts on a stack or on leading scripts (see
        // `scripts_group_their_base`).
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => {
            if matches!(
                arena.node(base),
                CompactNode::PreScripts { .. } | CompactNode::Nary { .. }
            ) {
                return AtomType::Ord;
            }
            if let Some(class) = stack_class(arena, base, depth + 1) {
                if !matches!(class, AtomType::Rel | AtomType::Bin) {
                    return AtomType::Ord;
                }
                if style == MathStyle::Text {
                    return class;
                }
            }
            classify_node_c_depth(arena, base, style, depth + 1)
        },
        CompactNode::PreScripts { base, .. } => {
            classify_node_c_depth(arena, base, style, depth + 1)
        },
        CompactNode::Overscript {
            base, over: mark, ..
        }
        | CompactNode::Underscript {
            base, under: mark, ..
        } => match *arena.node(mark) {
            CompactNode::Symbol(_, sid) => mark_atom(arena.str_val(sid)),
            _ => None,
        }
        .unwrap_or_else(|| classify_node_c_depth(arena, base, style, depth + 1)),
        CompactNode::UnderOver { .. }
            if crate::ast::stack_decoration(arena, id) == Some(crate::ast::Decoration::Line) =>
        {
            AtomType::Ord
        },
        CompactNode::UnderOver { base, .. } => classify_node_c_depth(arena, base, style, depth + 1),
        CompactNode::Accent { accent, .. } => accent_atom(accent),
        // Keep heap and compact classification identical. Native tables are
        // ordinary noads until a fence or explicit MathAtom wrapper changes
        // their class.
        CompactNode::Array { .. } => AtomType::Ord,
        CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
            classify_node_c_depth(arena, content, style, depth + 1)
        },
        CompactNode::Phantom(..) => AtomType::Ord,
        CompactNode::Reflect { .. } => AtomType::Ord,
        CompactNode::Cancel { content, .. } => {
            classify_node_c_depth(arena, content, style, depth + 1)
        },
        // TeX's `\big` boxes its delimiter, so the result is an ordinary
        // atom; `\bigl`/`\bigr`/`\bigm` add an explicit MathAtom class.
        CompactNode::Scaled { .. } => AtomType::Ord,
        CompactNode::RaiseBox { content, .. } => {
            classify_node_c_depth(arena, content, style, depth + 1)
        },
        CompactNode::Color { content, .. } => {
            classify_node_c_depth(arena, content, style, depth + 1)
        },
        CompactNode::Styled(_, span) => {
            let children = arena.children(span);
            if let Some(&first) = children.first() {
                classify_node_c_depth(arena, first, style, depth + 1)
            } else {
                AtomType::Ord
            }
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => classify_node_c_depth(
            arena,
            style.choose(display, text, script, script_script),
            style,
            depth + 1,
        ),
        CompactNode::MathAtom { atom_type, .. } => match atom_type {
            MathAtomType::Ord => AtomType::Ord,
            MathAtomType::Op => AtomType::Op,
            MathAtomType::Bin => AtomType::Bin,
            MathAtomType::Rel => AtomType::Rel,
            MathAtomType::Open => AtomType::Open,
            MathAtomType::Close => AtomType::Close,
            MathAtomType::Punct => AtomType::Punct,
            MathAtomType::Inner => AtomType::Inner,
        },
        CompactNode::Middle(sid) => {
            let s = arena.str_val(sid);
            symbol_atom(crate::ast::compact::middle_symbol_kind(s), s)
        },
        CompactNode::ColAlign(_)
        | CompactNode::Rule { .. }
        | CompactNode::StyleSwitch(_)
        | CompactNode::SizeScale(_)
        | CompactNode::Newline => AtomType::Ord,
    }
}

#[cfg(feature = "render")]
/// TeXBook spacing table values in mu (1 mu = 1/18 em).
/// 0 = no space, 1 = thin space (3mu), 2 = medium space (4mu), 3 = thick space (5mu).
/// Negative values indicate spacing only in display/text styles.
/// Look up a pair of atom types with `SPACING_TABLE[left][right]`.
pub(crate) const SPACING_TABLE: [[i8; 8]; 8] = [
    //         Ord  Op  Bin  Rel  Open Close Punct Inner
    /* Ord   */
    [0, 1, -2, -3, 0, 0, 0, -1],
    /* Op    */ [1, 1, 0, -3, 0, 0, 0, -1],
    /* Bin   */ [-2, -2, 0, 0, -2, 0, 0, -2],
    /* Rel   */ [-3, -3, 0, 0, -3, 0, 0, -3],
    /* Open  */ [0, 0, 0, 0, 0, 0, 0, 0],
    /* Close */ [0, 1, -2, -3, 0, 0, 0, -1],
    /* Punct */ [-1, -1, 0, -1, -1, -1, -1, -1],
    /* Inner */ [-1, 1, -2, -3, -1, 0, -1, -1],
];

#[cfg(feature = "render")]
/// Reclassify binary operators based on context (TeXBook Ch. 26).
///
/// In TeX, a `Bin` atom is reclassified as `Ord` in certain contexts:
///
///   * **Right atom is `Bin`**: becomes `Ord` when the left atom is
///     `None` (start of expression), `Bin`, `Op`, `Rel`, `Open`, or `Punct`.
///   * **Left atom is `Bin`**: becomes `Ord` when the right atom is
///     `Rel`, `Close`, `Punct`, or `None` (end of expression).
///
/// Returns the adjusted `(left, right)` atom types to be used for the
/// spacing-table lookup.
#[inline]
pub fn adjust_bin_context(
    left: Option<AtomType>,
    right: Option<AtomType>,
) -> (Option<AtomType>, Option<AtomType>) {
    let mut l = left;
    let mut r = right;

    // Right atom is Bin and context says it should be Ord
    if r == Some(AtomType::Bin) {
        match l {
            None
            | Some(AtomType::Bin)
            | Some(AtomType::Op)
            | Some(AtomType::Rel)
            | Some(AtomType::Open)
            | Some(AtomType::Punct) => {
                r = Some(AtomType::Ord);
            },
            _ => {},
        }
    }

    // Left atom is Bin and context says it should be Ord
    if l == Some(AtomType::Bin) {
        match r {
            None | Some(AtomType::Rel) | Some(AtomType::Close) | Some(AtomType::Punct) => {
                l = Some(AtomType::Ord);
            },
            _ => {},
        }
    }

    (l, r)
}

#[cfg(test)]
mod tests {
    use super::AtomType::{Bin, Close, Inner, Op, Open, Ord, Punct, Rel};
    use super::is_unspaced_list;

    #[test]
    fn unspaced_lists_follow_the_spacing_table() {
        // `≈≈`, `::=` (`:` is a relation), `−−` (each binary operator is
        // ordinary in a list of its own), `..`, `()`.
        for atoms in [
            &[Rel, Rel][..],
            &[Rel, Rel, Rel],
            &[Bin, Bin],
            &[Ord, Ord, Ord],
            &[Open, Close],
            &[Ord, Punct],
            &[Rel, Punct],
        ] {
            assert!(is_unspaced_list(atoms), "{atoms:?}");
        }
        // `=+`: the `+` after a relation is ordinary, spaced from it, as
        // `−=` spaces its ordinary `−` from the relation; `,,` spaces after
        // the first comma; an operator or inner atom is spaced from an
        // ordinary one; `a+b` keeps its binary operator.
        for atoms in [
            &[Rel, Bin][..],
            &[Bin, Rel],
            &[Rel, Ord],
            &[Punct, Punct],
            &[Ord, Op],
            &[Inner, Ord],
            &[Ord, Bin, Ord],
            &[Ord, Rel],
        ] {
            assert!(!is_unspaced_list(atoms), "{atoms:?}");
        }
    }
}
