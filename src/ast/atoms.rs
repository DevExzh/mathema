//! TeX's atom classes and the spacing between them (TeXBook p. 170 and
//! Chapter 26), for the compact tree. The renderer spaces atoms with these,
//! and normalization opens a group only where they space the same.

use crate::ast::arena::AstArena;
use crate::ast::compact::{CompactNode, NodeId};
use crate::ast::style::MathStyle;
use crate::ast::{MathAtomType, SymbolKind};
use smallvec::SmallVec;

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

#[inline]
pub(crate) fn is_invisible(text: &str) -> bool {
    // U+2061 to U+2064 alone.
    matches!(text.as_bytes(), [0xE2, 0x81, 0xA1..=0xA4])
}

/// Compact-AST version of `is_space`.
pub(crate) fn is_space_c(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Space(_) => true,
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

/// What a binary operator is before `next`.
pub(crate) fn bin_before(next: Option<AtomType>) -> AtomType {
    match next {
        None | Some(AtomType::Rel | AtomType::Close | AtomType::Punct) => AtomType::Ord,
        Some(_) => AtomType::Bin,
    }
}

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
        // A group is ordinary, and LaTeX's `\frac` and `\boxed` are groups.
        CompactNode::Row(_) | CompactNode::Fraction { .. } => AtomType::Ord,
        CompactNode::Boxed { .. } | CompactNode::Actuarial { .. } => AtomType::Ord,
        CompactNode::Fenced { .. } => AtomType::Inner,
        CompactNode::Sqrt(_) | CompactNode::Root { .. } => AtomType::Ord,
        CompactNode::Nary { .. } => AtomType::Op,
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
        | CompactNode::PreScripts { base, .. } => {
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

/// TeXBook spacing table values in mu (1 mu = 1/18 em).
/// 0 = no space, 1 = thin space (3mu), 2 = medium space (4mu), 3 = thick space (5mu).
/// Negative values indicate spacing only in display/text styles.
/// Entry: SPACING_TABLE[left][right]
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

/// A space between two atoms as TeX's table gives it: the width in display
/// and text styles, and in script styles, in its own units (1 thin, 2
/// medium, 3 thick).
type Gap = (u8, u8);

fn gap(entry: i8) -> Gap {
    if entry < 0 {
        (entry.unsigned_abs(), 0)
    } else {
        (entry as u8, entry as u8)
    }
}

fn join((a, b): Gap, (c, d): Gap) -> Gap {
    (a + c, b + d)
}

/// How a list is read: the renderer skips an invisible operator (U+2061 to
/// U+2064), while LaTeX writes the function application as `\mathord{}`,
/// an ordinary atom.
#[derive(Clone, Copy)]
struct Reading {
    style: MathStyle,
    invisible_atoms: bool,
}

impl Reading {
    /// Whether a node is no atom: a space or a style or size switch.
    fn skips(self, arena: &AstArena, id: NodeId) -> bool {
        match *arena.node(id) {
            CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_) | CompactNode::Space(_) => true,
            CompactNode::Symbol(_, text) => {
                !self.invisible_atoms && is_invisible(arena.str_val(text))
            },
            _ => false,
        }
    }

    /// The class of `id`: an invisible operator read as an atom is the
    /// ordinary atom `\mathord{}`.
    fn class(self, arena: &AstArena, id: NodeId) -> AtomType {
        if is_invisible_symbol(arena, id) {
            AtomType::Ord
        } else {
            classify_node_c_in(arena, id, self.style)
        }
    }

    /// The atom of the node at the start of `ids`, which a binary operator
    /// is only before an atom it can be binary to (as `first_atom_c`).
    fn first_atom(self, arena: &AstArena, ids: &[NodeId]) -> AtomType {
        let atom = self.class(arena, ids[0]);
        if atom != AtomType::Bin {
            return atom;
        }
        let next = ids[1..].iter().find(|&&id| !self.skips(arena, id));
        bin_before(next.map(|&id| self.class(arena, id)))
    }
}

/// The spaces between the atoms of `ids`, set as one list from its start as
/// the renderer sets one: one per atom after the first.
fn gaps(arena: &AstArena, ids: &[NodeId], reading: Reading) -> SmallVec<[Gap; 16]> {
    let style = reading.style;
    let mut found = SmallVec::new();
    let mut previous: Option<AtomType> = None;
    for (index, &id) in ids.iter().enumerate() {
        if reading.skips(arena, id) {
            continue;
        }
        let raw = reading.first_atom(arena, &ids[index..]);
        let (left, current) = adjust_bin_context(previous, Some(raw));
        let current = current.unwrap_or(raw);
        if let Some(left) = left {
            found.push(gap(SPACING_TABLE[left as usize][current as usize]));
        }
        previous = Some(if is_invisible_symbol(arena, id) {
            current
        } else {
            right_atom_c(arena, id, current, style)
        });
    }
    found
}

fn is_invisible_symbol(arena: &AstArena, id: NodeId) -> bool {
    matches!(*arena.node(id), CompactNode::Symbol(_, text) if is_invisible(arena.str_val(text)))
}

/// Whether `id` is an atom whose class no neighbour changes: what spaces the
/// atoms after it is the same whatever comes before it.
fn is_anchor(arena: &AstArena, id: NodeId, reading: Reading) -> bool {
    !reading.skips(arena, id) && reading.class(arena, id) != AtomType::Bin
}

/// How far the context of a group is looked at before it is kept unopened.
pub(crate) const CONTEXT: usize = 32;

/// Whether `id` is an ordinary atom in every style and either reading of
/// invisible operators: no switch, space, group or style choice.
fn is_plain_ord(arena: &AstArena, id: NodeId) -> bool {
    is_plain_ord_depth(arena, id, 0)
}

fn is_plain_ord_depth(arena: &AstArena, id: NodeId, depth: usize) -> bool {
    match *arena.node(id) {
        // A font change is classed by its first atom and set as its atoms
        // are: ordinary atoms at both ends make it one on either side.
        CompactNode::Styled(_, span) => {
            let children = arena.children(span);
            depth < 8
                && matches!((children.first(), children.last()), (Some(&first), Some(&last))
                    if is_plain_ord_depth(arena, first, depth + 1)
                        && (last == first || is_plain_ord_depth(arena, last, depth + 1)))
        },
        CompactNode::Identifier(_) | CompactNode::Number(_) => true,
        CompactNode::StyleSwitch(_)
        | CompactNode::SizeScale(_)
        | CompactNode::Space(_)
        | CompactNode::Newline
        | CompactNode::Row(_)
        | CompactNode::MathChoice { .. } => false,
        CompactNode::Symbol(_, text) if is_invisible(arena.str_val(text)) => false,
        _ => classify_node_c_in(arena, id, MathStyle::Text) == AtomType::Ord,
    }
}

/// Whether opening the group `group` (a `Row`, possibly empty) between the
/// nodes `left` and `right` of its list leaves every space TeX puts between
/// atoms as it was: whether the list then sets as wide, with each atom where
/// it was. A group is an ordinary atom whose own list starts afresh, so
/// opening it may turn a binary operator or relation at its edge, or its
/// neighbours, into another class (`a{+b}`, `{a,}b`, `x={}`).
///
/// Only the atoms up to the nearest atom on each side that no neighbour can
/// reclassify are looked at. A group with a line break is never opened: its
/// lines would join the list's.
///
/// An invisible operator (U+2061 to U+2064) is no atom to the renderer, and
/// may be one in markup that writes it: with `markup` the group opens alike
/// under both readings. LaTeX writes it as `\mathord{}`, an ordinary atom,
/// and without `markup` it is read as that.
pub(crate) fn opening_keeps_spacing(
    arena: &AstArena,
    left: &[NodeId],
    group: NodeId,
    right: &[NodeId],
    markup: bool,
) -> bool {
    let CompactNode::Row(span) = *arena.node(group) else {
        return false;
    };
    let children = arena.children(span);
    // Only the nearest nodes can matter (see below).
    let left = &left[left.len().saturating_sub(CONTEXT + 1)..];
    let right = &right[..right.len().min(CONTEXT + 1)];
    let is_break = |id: &NodeId| matches!(*arena.node(*id), CompactNode::Newline);
    if children.iter().any(is_break) {
        return false;
    }
    // The whole list: its atoms are the group's either way.
    if left.is_empty() && right.is_empty() {
        return true;
    }
    // A group that starts and ends with an ordinary atom opens alike in any
    // list: each neighbour meets an Ord either way, and those atoms are
    // anchors to what is inside.
    if let (Some(&first), Some(&last)) = (children.first(), children.last())
        && is_plain_ord(arena, first)
        && (last == first || is_plain_ord(arena, last))
    {
        return true;
    }
    // An empty group next to an ordinary atom: no space parts the two, and
    // the atom on its other side meets an Ord either way.
    if children.is_empty()
        && (left.last().is_some_and(|&id| is_plain_ord(arena, id))
            || right.first().is_some_and(|&id| is_plain_ord(arena, id)))
    {
        return true;
    }
    let choices = |ids: &[NodeId]| {
        ids.iter()
            .any(|&id| matches!(*arena.node(id), CompactNode::MathChoice { .. }))
    };
    // A line break starts a list of its own.
    let left = match left.iter().rposition(is_break) {
        Some(at) => &left[at + 1..],
        None => left,
    };
    let right = match right.iter().position(is_break) {
        Some(at) => &right[..at],
        None => right,
    };
    let styles: &[MathStyle] = if choices(children) || choices(left) || choices(right) {
        &[
            MathStyle::Display,
            MathStyle::Text,
            MathStyle::Script,
            MathStyle::ScriptScript,
        ]
    } else {
        &[MathStyle::Text]
    };
    // The renderer skips an invisible operator, which markup may also write
    // as an atom; LaTeX writes it as the atom `\mathord{}`. Without one both
    // readings are the same.
    let invisible = |ids: &[NodeId]| ids.iter().any(|&id| is_invisible_symbol(arena, id));
    let both = markup && (invisible(children) || invisible(left) || invisible(right));
    let readings = styles.iter().flat_map(move |&style| {
        let readings: &[bool] = if both { &[false, true] } else { &[true] };
        readings.iter().map(move |&invisible_atoms| Reading {
            style,
            invisible_atoms,
        })
    });
    readings.into_iter().all(|reading| {
        // Without an anchor the window starts at the start of the list.
        let start: usize = left
            .iter()
            .rposition(|&id| is_anchor(arena, id, reading))
            .unwrap_or_default();
        let end = match right.iter().position(|&id| is_anchor(arena, id, reading)) {
            Some(at) => at + 1,
            None => right.len(),
        };
        if left.len() - start > CONTEXT || end > CONTEXT {
            return false;
        }
        spaces_alike(
            arena,
            &left[start..],
            group,
            children,
            &right[..end],
            reading,
        )
    })
}

fn spaces_alike(
    arena: &AstArena,
    left: &[NodeId],
    group: NodeId,
    children: &[NodeId],
    right: &[NodeId],
    reading: Reading,
) -> bool {
    let atoms = |ids: &[NodeId]| ids.iter().filter(|&&id| !reading.skips(arena, id)).count();
    let mut closed: SmallVec<[NodeId; 16]> = SmallVec::from_slice(left);
    closed.push(group);
    closed.extend_from_slice(right);
    let mut open: SmallVec<[NodeId; 16]> = SmallVec::from_slice(left);
    open.extend_from_slice(children);
    open.extend_from_slice(right);
    let outer = gaps(arena, &closed, reading);
    let opened = gaps(arena, &open, reading);
    // The gaps before the group's atom, the one after it, and the rest.
    let before = atoms(left);
    if atoms(children) == 0 {
        // The group was an empty atom: the spaces on its sides meet.
        let mut expected: SmallVec<[Gap; 16]> = SmallVec::new();
        match (before, atoms(right)) {
            (0, _) | (_, 0) => {
                // At an end of the list its space goes.
                let edge = if before == 0 { 0 } else { before - 1 };
                if outer.get(edge).is_some_and(|&gap| gap != (0, 0)) {
                    return false;
                }
                expected.extend(
                    outer
                        .iter()
                        .enumerate()
                        .filter(|&(i, _)| i != edge)
                        .map(|(_, &g)| g),
                );
            },
            _ => {
                expected.extend_from_slice(&outer[..before - 1]);
                expected.push(join(outer[before - 1], outer[before]));
                expected.extend_from_slice(&outer[before + 1..]);
            },
        }
        return expected == opened;
    }
    let inner = gaps(arena, children, reading);
    let mut expected: SmallVec<[Gap; 16]> = SmallVec::from_slice(&outer[..before]);
    expected.extend_from_slice(&inner);
    expected.extend_from_slice(&outer[before..]);
    expected == opened
}
