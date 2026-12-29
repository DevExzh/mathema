use smallvec::SmallVec;

use crate::ast::arena::AstArena;
use crate::ast::compact::{CompactExpr, CompactNode, NodeId, NodeSpan, StrId};
use crate::ast::*;

/// The result of a step of the recursive compact normalization. The error is
/// boxed: a failure (a cancelled request, a list past the arena's limits) is
/// rare, and an unoptimized build gives every `?` in the recursion its own
/// copy of the result, so a small one keeps each level of nesting cheap.
type Step<T> = std::result::Result<T, Box<crate::error::Error>>;

/// Normalize a math expression in place.
///
/// Applies the following simplifications bottom-up:
/// 1. Flatten nested Rows: `Row([a, Row([b, c]), d])` → `Row([a, b, c, d])`
/// 2. Unwrap single-child Rows: `Row([x])` → `x`
/// 3. Merge adjacent Text nodes with the same style
///    3b. Merge adjacent Number nodes
///    3c. Merge adjacent ASCII Identifier nodes in the name of an operator
///
///    None of them joins the name of a function, before U+2061 FUNCTION
///    APPLICATION, or its argument, after it, with a neighbour.
/// 4. Remove empty Rows from node lists
///
/// # Errors
///
/// A tree deeper than [`MAX_AST_DEPTH`] returns
/// [`Error::LimitExceeded`](crate::Error::LimitExceeded) with
/// [`LimitKind::Depth`](crate::LimitKind::Depth) and is left unchanged. A
/// tree within that depth always normalizes, however wide its lists.
pub fn normalize_expr(expr: &mut MathExpr) -> crate::Result<()> {
    super::validate_ast_depth(expr)?;
    // The compact normalizer is the one conversion uses. Attributes have
    // their place in the compact tree: around a list they are those of what
    // it holds, and what leaves its node takes them along. A group opens
    // only if it holds ordinary atoms, which the compact tree decides. The
    // heap pass is left for a tree the arena cannot hold (a list longer than
    // a compact span). The depth check above bounds its recursion.
    if let Ok(mut compact) = CompactExpr::from_math_expr_after_validation(expr)
        && normalize_compact_expr_trusted(&mut compact).is_ok()
    {
        *expr = compact.to_math_expr_trusted();
        return Ok(());
    }
    normalize_nodes_depth(&mut expr.nodes, 0);
    Ok(())
}

/// What becomes of neighbouring ASCII identifiers. Each letter is an atom of
/// its own in TeX, MathML (`<mi>k</mi><mi>r</mi>`) and MTEF: only the letters of
/// an operator's name are one identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Identifiers {
    /// They stay apart, in names too.
    Apart,
    JoinedInNames,
    /// In a name.
    Joined,
}

/// What a target has normalization leave alone.
#[derive(Debug, Clone, Copy)]
struct Rules {
    identifiers: Identifiers,
    /// Whether the argument of a function is one node (see [`applies_to_next`]),
    /// and the name and the argument join no neighbour ([`parts_application`]).
    keeps_arguments: bool,
    /// Restrict normalization to empty-base script attachment. This keeps
    /// reader grouping and token boundaries intact for parse-once writers
    /// while applying the semantic leading-script rule.
    leading_only: bool,
    /// Whether a group of one node stays where it does not open
    /// (`{\sideset{_a}{}\sum}`): markup writes it. The LaTeX writer writes
    /// one node without braces, so a tree for LaTeX has it unwrapped.
    keeps_spacing_groups: bool,
}

impl Rules {
    const DEFAULT: Self = Self {
        identifiers: Identifiers::JoinedInNames,
        keeps_arguments: true,
        leading_only: false,
        keeps_spacing_groups: false,
    };

    /// Those for what a node has above, below or beside it: it is no part of a
    /// name that the node is in.
    fn beside(self) -> Self {
        let identifiers = match self.identifiers {
            Identifiers::Apart => Identifiers::Apart,
            Identifiers::JoinedInNames | Identifiers::Joined => Identifiers::JoinedInNames,
        };
        Self {
            identifiers,
            ..self
        }
    }

    /// Those in the name of an operator.
    fn in_name(self) -> Self {
        let identifiers = match self.identifiers {
            Identifiers::Apart => Identifiers::Apart,
            Identifiers::JoinedInNames | Identifiers::Joined => Identifiers::Joined,
        };
        Self {
            identifiers,
            ..self
        }
    }
}

/// Whether a node is U+2061, FUNCTION APPLICATION: it applies what is before
/// it to the one node after it, which is the argument whatever it holds. Scripts
/// do not lead it: they would be a node with it, and the argument would be none.
fn applies_to_next(arena: &AstArena, id: NodeId) -> bool {
    matches!(*arena.node(id), CompactNode::Symbol(_, sid) if arena.str_val(sid) == "\u{2061}")
}

/// Heap form of [`applies_to_next`].
fn applies_to_next_math(node: &MathNode) -> bool {
    matches!(node, MathNode::Symbol(_, text) if text == "\u{2061}")
}

/// Whether the nodes at `at` and `at + 1` of a list of `len` nodes stay apart
/// because one of them is a part of a function application, `role(i)` telling
/// what node `i` is: U+2061 just before the first makes it an argument, unless
/// that U+2061 is the argument of one before it (`x⁡⁡1`, see [`arguments`]),
/// and U+2061 just after the second makes that a name. Neither
/// joins a neighbour, so `\text{ab}\text{cd}⁡x` keeps the name `cd` (as
/// MathML `<mi>S</mi><mi>I</mi><mo>⁡</mo>` has `I`), `12 3⁡x` the name `3`
/// and `f⁡\text{a}\text{b}` the argument `a`. Every merge of texts, numbers
/// and identifiers asks this where the target keeps arguments
/// ([`Rules::keeps_arguments`]), and so does [`joins_next`], which predicts
/// them. LaTeX and MTEF have no application (U+2061 is written `{}` or
/// dropped), so there the parts join as their neighbours would: what is
/// written reads back the same.
fn parts_application(len: usize, at: usize, role: impl Fn(usize) -> Role) -> bool {
    let applies = |i: usize| role(i) == Role::Application;
    if applies(at) || at + 2 < len && applies(at + 2) {
        return true;
    }
    if at == 0 || role(at) == Role::Nothing || !applies(at - 1) {
        return false;
    }
    // Where it is open whether there is a name before the applications, the
    // nodes stay apart.
    let (mut applications, mut named) = (0_usize, false);
    for i in (0..at).rev() {
        match role(i) {
            Role::Nothing => {},
            Role::Application => applications += 1,
            before => {
                named = before == Role::Other;
                break;
            },
        }
    }
    applications % 2 == 1 || !named
}

/// The [`role`] of a node for [`parts_application`]. `{}` and what fills an
/// empty OMML argument read back as each other and as an empty group, so none
/// of them is surely a name.
fn role_beside(arena: &AstArena, id: NodeId) -> Role {
    match *arena.node(id) {
        CompactNode::Symbol(_, text) if arena.str_val(text) == "\u{200B}" => Role::Empty,
        _ if is_empty_ordinary(arena, id) => Role::Empty,
        _ => role(arena, id),
    }
}

/// Heap form of [`role_beside`].
fn role_beside_math(node: &MathNode) -> Role {
    match node {
        MathNode::Symbol(_, text) if text == "\u{200B}" => Role::Empty,
        MathNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } if matches!(&**content, MathNode::Row(nodes) if nodes.is_empty()) => Role::Empty,
        node => role_math(node),
    }
}

/// For each node of a heap list but the last, whether it and the next stay
/// apart by [`parts_application`] under `rules`.
fn parted_applications_math(nodes: &[MathNode], rules: Rules) -> Vec<bool> {
    (0..nodes.len().saturating_sub(1))
        .map(|at| {
            rules.keeps_arguments
                && parts_application(nodes.len(), at, |i| role_beside_math(&nodes[i]))
        })
        .collect()
}

fn normalize_nodes_depth(nodes: &mut Vec<MathNode>, depth: usize) {
    normalize_nodes_depth_with_identifiers(nodes, depth, Rules::DEFAULT);
}

fn normalize_nodes_depth_with_identifiers(nodes: &mut Vec<MathNode>, depth: usize, rules: Rules) {
    normalize_nodes_keeping_breaks(nodes, depth, rules, false);
}

/// Normalize a heap table cell. A line break in it stays inside a group, as a
/// bare `\\` would end the table row when written (see
/// [`normalize_array_cell`]).
fn normalize_array_cell_math(cell: &mut Vec<MathNode>, depth: usize, rules: Rules) {
    normalize_nodes_keeping_breaks(cell, depth, rules, true);
    // The cell already scopes a lone group's size.
    if let [MathNode::Row(inner)] = cell.as_mut_slice()
        && inner
            .iter()
            .any(|node| matches!(node, MathNode::SizeSwitch(_)))
        && !inner.contains(&MathNode::LineBreak)
    {
        *cell = std::mem::take(inner);
    }
    for node in cell {
        if matches!(node, MathNode::LineBreak) {
            *node = MathNode::Row(vec![MathNode::LineBreak]);
        }
    }
}

fn normalize_nodes_keeping_breaks(
    nodes: &mut Vec<MathNode>,
    depth: usize,
    rules: Rules,
    keep_break_groups: bool,
) {
    // Phase 1: recursively normalize each child
    if rules.identifiers == Identifiers::Joined {
        normalize_in_name_math(nodes, depth, rules);
    } else {
        for node in nodes.iter_mut() {
            normalize_node_depth_with_identifiers(node, depth, rules);
        }
    }

    // Phase 2: flatten Row children into the parent list
    let mut flattened = Vec::with_capacity(nodes.len());
    for node in nodes.drain(..) {
        match node {
            MathNode::Row(children)
                if rules.keeps_arguments && flattened.last().is_some_and(applies_to_next_math) =>
            {
                flattened.push(MathNode::Row(children));
            },
            MathNode::Row(children) if children.is_empty() => {
                // Phase 4: remove empty Rows
            },
            MathNode::Row(children)
                if is_idotsint_math(&children)
                    || children.iter().any(is_declaration_math)
                    || keep_break_groups && children.contains(&MathNode::LineBreak) =>
            {
                // Explicit groups containing a direct style declaration must
                // remain grouped so the declaration cannot leak to siblings.
                flattened.push(MathNode::Row(children));
            },
            MathNode::Row(children) => {
                // Flatten
                for child in children {
                    flattened.push(child);
                }
            },
            other => flattened.push(other),
        }
    }

    let mut settled = settle_nodes(flattened, rules);
    // A group that is nobody's argument is opened as any other is, again where
    // what it held moves the arguments; all are if that goes on.
    let (mut all, mut passes) = (false, 0);
    while rules.keeps_arguments && open_groups_math(&mut settled, keep_break_groups, all) {
        if rules.identifiers == Identifiers::Joined {
            // In a name what was in an argument is now in the name.
            normalize_in_name_math(&mut settled, depth, rules);
        }
        settled = settle_nodes(settled, rules);
        if all {
            break;
        }
        passes += 1;
        all = passes == OPENING_PASSES;
    }
    *nodes = settled;
}

/// The most n-ary operators nested as bodies of one another that a list is
/// given (`\sum\sum x`): a longer run starts a new one, which keeps a
/// formula within the reader's depth limit. The LaTeX writer ends the empty
/// body of the operator before such a run with an empty atom.
pub(crate) const MAX_OPERATOR_BODY_NESTING: usize = 32;

/// Whether the LaTeX reader takes `id`, after an n-ary operator, as its body.
/// A row or cell break ends the body; `\middle` is not read as a fence
/// separator there; a size or style declaration applies to the rest of the
/// list, as in the parser's `starts_declaration`. U+2061 separates a name
/// from its argument, including after the last operator of a chain.
pub(crate) fn is_operator_body(arena: &AstArena, id: NodeId) -> bool {
    !matches!(
        *arena.node(id),
        CompactNode::Newline
            | CompactNode::ColAlign(_)
            | CompactNode::Middle(_)
            | CompactNode::SizeScale(_)
            | CompactNode::StyleSwitch(_)
    ) && !applies_to_next(arena, id)
}

/// How deep n-ary operators are nested as bodies in `id`, counting `id`,
/// up to one more than [`MAX_OPERATOR_BODY_NESTING`].
pub(crate) fn operator_body_nesting(arena: &AstArena, mut id: NodeId) -> usize {
    let mut depth = 0;
    while depth <= MAX_OPERATOR_BODY_NESTING
        && let CompactNode::Nary { body, .. } = *arena.node(id)
    {
        depth += 1;
        if !body.is_some() {
            break;
        }
        id = body;
    }
    depth
}

/// The n-ary operator without a body that `id` ends with as the LaTeX writer
/// writes it (`writer::latex::trailing_operator`: `id` itself, the base of
/// leading scripts, a body written bare), which takes the next node of its
/// list as its body. One with typesetting attributes keeps them to itself.
/// A bare large operator symbol (`<mo>∑</mo>`) is left as it is: the writer
/// writes it with its body (`write_large_op_chain`).
pub(crate) fn trailing_operator(arena: &AstArena, id: NodeId) -> Option<NodeId> {
    if !matches!(
        *arena.node(id),
        CompactNode::PreScripts { .. } | CompactNode::Nary { .. }
    ) || arena.attrs(id).is_some()
    {
        return None;
    }
    crate::writer::latex::trailing_operator(arena, id).filter(|&operator| {
        matches!(*arena.node(operator), CompactNode::Nary { .. }) && arena.attrs(operator).is_none()
    })
}

/// The character of a large operator symbol that the LaTeX reader reads as
/// an n-ary operator.
pub(crate) fn large_operator_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let op = chars.next()?;
    (chars.next().is_none() && crate::unicode::symbols::is_latex_nary(op)).then_some(op)
}

/// Whether `id` is a group in which an n-ary operator without a body takes
/// the next node as its body (see [`attach_operator_bodies`]).
fn holds_operator_without_body(arena: &AstArena, id: NodeId) -> bool {
    matches!(*arena.node(id), CompactNode::Row(span)
    if arena.children(span).windows(2).any(|pair| {
        trailing_operator(arena, pair[0]).is_some() && is_operator_body(arena, pair[1])
    }))
}

/// Whether `id` is a group of more than one node holding an n-ary operator,
/// which may become that operator with its body alone once bodies are
/// attached (`{\int\relax a}`) or what follows a body is merged into it
/// (`{\oint {1}1}`, `{\oint\text{a}\text{}}`): see [`operator_group`].
fn holds_operator_with_more(arena: &AstArena, id: NodeId) -> bool {
    matches!(*arena.node(id), CompactNode::Row(span)
    if span.len() >= 2 && arena.children(span).iter().any(|&child| {
        matches!(*arena.node(child), CompactNode::Nary { .. } | CompactNode::PreScripts { .. })
    }))
}

/// A group beside other nodes of a list that holds only an n-ary operator
/// with the body it took (`a{\int\relax{}}`), or one that is that operator
/// once what followed its body joined the body (`a{\oint {1}1}`), is an
/// ordinary atom of it, as
/// the LaTeX reader reads `a{\int{}}` and TeX sets both: neither a group of
/// one node, which would open, nor the operator alone. (MathML's plain row
/// is read as such a group.)
fn operator_group(arena: &mut AstArena, id: NodeId, took_body: bool) {
    // Unless it took the next node here, an operator must have a body: one
    // without is left to the group rules.
    let has_body = |arena: &AstArena, nary: NodeId| {
        took_body || crate::ast::atoms::is_nary_with_body(arena, nary)
    };
    let operator = match *arena.node(id) {
        CompactNode::Row(span) => match *arena.children(span) {
            [only]
                if matches!(*arena.node(only), CompactNode::Nary { .. })
                    && has_body(arena, only) =>
            {
                only
            },
            _ => return,
        },
        // The group of one node was replaced by it.
        node @ CompactNode::Nary { .. } if has_body(arena, id) => arena.push_node(node),
        // A group of leading scripts stays one (`{{}^{a}\int x}`).
        _ => return,
    };
    *arena.node_mut_in_place(id) = CompactNode::MathAtom {
        atom_type: MathAtomType::Ord,
        content: operator,
    };
}

/// An ordinary atom of a large operator symbol and one node
/// (`<mrow data-mjx-texclass="ORD"><mo>∏</mo><mi>a</mi></mrow>`) is the
/// operator with that node as its body, as the LaTeX reader reads the
/// `{\prod a}` the writer writes for it.
fn ordinary_operator_body(arena: &mut AstArena, content: NodeId) {
    let CompactNode::Row(span) = *arena.node(content) else {
        return;
    };
    // A row that is one operator with the body it took.
    if let [only] = *arena.children(span)
        && let node @ CompactNode::Nary { .. } = *arena.node(only)
        && arena.attrs(only).is_none()
    {
        *arena.node_mut_in_place(content) = node;
        return;
    }
    // An operator and the body it takes, which may be a run of bare
    // operators each taking the next (`<mo>∮</mo><mo>∏</mo><mspace/>`).
    let Some((&operator, rest)) = arena.children(span).split_first() else {
        return;
    };
    let Some((&last, run)) = rest.split_last() else {
        return;
    };
    let CompactNode::Symbol(SymbolKind::LargeOp, sid) = *arena.node(operator) else {
        return;
    };
    let Some(op) = large_operator_char(arena.str_val(sid)) else {
        return;
    };
    if arena.attrs(operator).is_some()
        || !is_operator_body(arena, last)
        || !run
            .iter()
            .all(|&id| crate::writer::latex::is_bare_large_op(arena, id))
        // Each operator of the run takes the next, so the chain takes all.
        || !rest.iter().all(|&id| is_operator_body(arena, id))
        || run.len() + operator_body_nesting(arena, last) >= MAX_OPERATOR_BODY_NESTING
    {
        return;
    }
    let mut reversed: SmallVec<[NodeId; 8]> = rest.iter().rev().copied().collect();
    let Some(body) = operator_body_chain(arena, &mut reversed) else {
        return;
    };
    if !reversed.is_empty() {
        return;
    }
    *arena.node_mut_in_place(content) = CompactNode::Nary {
        op,
        sub: NodeId::NONE,
        sup: NodeId::NONE,
        body,
        limits: LimitStyle::Default,
    };
}

/// Give an n-ary operator without a body the node after it as its body, as
/// the LaTeX reader reads `\sum_{1}a`. TeX sets the two alike either way
/// (`\sum_{1}\relax a` is as wide), and MathML keeps the body as the next
/// node: the trees from both agree. An operator taken as a body takes the node after it first, as the
/// reader nests `\sum\int x`, up to [`MAX_OPERATOR_BODY_NESTING`].
fn attach_operator_bodies(arena: &mut AstArena, list: &mut SmallVec<[NodeId; 8]>) {
    if list.len() < 2 || !list.iter().any(|&id| writes_next_as_body(arena, id)) {
        return;
    }
    let mut reversed: SmallVec<[NodeId; 8]> = SmallVec::with_capacity(list.len());
    for &id in list.iter().rev() {
        // Leading scripts on an atom of another class would make it an
        // ordinary atom in the group the body is written in (`{{}_{2}=}`):
        // the scripts on nothing are the body and the atom follows it,
        // as `\sum{}_2=x` is read.
        if let Some(&next) = reversed.last()
            && is_classed_prescripts(arena, next)
            && arena.attrs(next).is_none()
            && writes_next_as_body(arena, id)
            && let CompactNode::PreScripts {
                base,
                pre_sub,
                pre_sup,
            } = *arena.node(next)
        {
            let nothing = arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
            *arena.node_mut_in_place(next) = match (pre_sub.is_some(), pre_sup.is_some()) {
                (true, true) => CompactNode::SubSup {
                    base: nothing,
                    sub: pre_sub,
                    sup: pre_sup,
                },
                (true, false) => CompactNode::Subscript {
                    base: nothing,
                    sub: pre_sub,
                },
                _ => CompactNode::Superscript {
                    base: nothing,
                    sup: pre_sup,
                },
            };
            reversed.pop();
            reversed.push(base);
            reversed.push(next);
        }
        if let Some(&body) = reversed.last()
            && is_operator_body(arena, body)
            && let Some(operator) = trailing_operator(arena, id)
            && let Some(body) = operator_body_chain(arena, &mut reversed)
            && let CompactNode::Nary { body: slot, .. } = arena.node_mut_in_place(operator)
        {
            *slot = body;
        }
        reversed.push(id);
    }
    reversed.reverse();
    *list = reversed;
}

/// The n-ary operator whose body ends `id` (`\sum x`, `\int\sum x`, a base
/// of leading scripts), as the next node of the list follows it.
fn last_body_holder(arena: &AstArena, id: NodeId) -> Option<NodeId> {
    let (mut id, mut holder) = (id, None);
    for _ in 0..=2 * MAX_OPERATOR_BODY_NESTING {
        match *arena.node(id) {
            CompactNode::PreScripts { base, .. } => id = base,
            CompactNode::Nary { body, .. } if crate::ast::atoms::is_nary_with_body(arena, id) => {
                holder = Some(id);
                id = body;
            },
            _ => return holder,
        }
    }
    None
}

/// A body and the node after it that would be one token as neighbours in a
/// list (digits, text: `\sum {1}1`) are one body, as MathML, which has no
/// group around a body, reads them: TeX sets the two alike.
fn merge_into_bodies(
    arena: &mut AstArena,
    list: &mut SmallVec<[NodeId; 8]>,
    rules: Rules,
) -> Step<()> {
    let mut i = 0;
    while i + 1 < list.len() {
        let next = list[i + 1];
        // A large operator symbol that a group of its own ended as a body
        // takes the next node as the writer writes it (`\sum\prod x`).
        if let Some(holder) = last_body_holder(arena, list[i])
            && let CompactNode::Nary { body, .. } = *arena.node(holder)
            && crate::writer::latex::is_bare_large_op(arena, body)
            // A sign's own size must not spread to the next node.
            && arena.attrs(body).is_none()
            && is_operator_body(arena, next)
            && !is_classed_prescripts(arena, next)
            && operator_body_nesting(arena, list[i]) < MAX_OPERATOR_BODY_NESTING
            && !list
                .get(i + 1..i + 3)
                .is_some_and(|rest| is_idotsint_ids(arena, &[body, rest[0], rest[1]]))
            && let CompactNode::Symbol(_, sid) = *arena.node(body)
            && let Some(op) = large_operator_char(arena.str_val(sid))
        {
            *arena.node_mut_in_place(body) = CompactNode::Nary {
                op,
                sub: NodeId::NONE,
                sup: NodeId::NONE,
                body: next,
                limits: LimitStyle::Default,
            };
            list.remove(i + 1);
            continue;
        }
        if let Some(holder) = last_body_holder(arena, list[i])
            && let CompactNode::Nary { body, .. } = *arena.node(holder)
            && !matches!(
                *arena.node(body),
                CompactNode::Nary { .. } | CompactNode::PreScripts { .. }
            )
        {
            let merged = settle_list(arena, SmallVec::from_slice(&[body, next]), rules)?;
            let token = |id: NodeId| {
                std::mem::discriminant(arena.node(id)) == std::mem::discriminant(arena.node(body))
                    && matches!(
                        *arena.node(id),
                        CompactNode::Number(_) | CompactNode::Text(..) | CompactNode::Identifier(_)
                    )
            };
            if let [one] = *merged
                && token(next)
                && token(one)
            {
                if let CompactNode::Nary { body: slot, .. } = arena.node_mut_in_place(holder) {
                    *slot = one;
                }
                list.remove(i + 1);
                continue;
            }
        }
        i += 1;
    }
    Ok(())
}

/// Whether the LaTeX writer writes the node after `id` as the body of an
/// operator `id` is or ends with: one normalization gives the body, or a
/// bare large operator symbol (`write_large_op_chain`).
fn writes_next_as_body(arena: &AstArena, id: NodeId) -> bool {
    crate::writer::latex::is_bare_large_op(arena, id)
        || matches!(
            *arena.node(id),
            CompactNode::PreScripts { .. } | CompactNode::Nary { .. }
        ) && crate::writer::latex::trailing_operator(arena, id).is_some()
}

/// Take the body of an n-ary operator from the end of `reversed`, the rest of
/// its list from last to first: the next node, and if that is a bare large
/// operator symbol, the run of them each taking the next as its body as the
/// writer writes them (`write_large_op_chain`, `\int\prod\bigcup x`), which
/// become n-ary operators with those bodies. A run that would nest too deep,
/// or the `∫⋯∫` of `\idotsint`, is left as it is.
fn operator_body_chain(
    arena: &mut AstArena,
    reversed: &mut SmallVec<[NodeId; 8]>,
) -> Option<NodeId> {
    reversed.last()?;
    let mut run = 1;
    while let Some(&operator) = reversed.len().checked_sub(run).map(|at| &reversed[at])
        && crate::writer::latex::is_bare_large_op(arena, operator)
        && arena.attrs(operator).is_none()
        && let Some(&next) = reversed.len().checked_sub(run + 1).map(|at| &reversed[at])
        && is_operator_body(arena, next)
    {
        let at = reversed.len() - run;
        if at >= 2 && is_idotsint_ids(arena, &[reversed[at], reversed[at - 1], reversed[at - 2]]) {
            return None;
        }
        run += 1;
    }
    let last = reversed[reversed.len() - run];
    if run + operator_body_nesting(arena, last) > MAX_OPERATOR_BODY_NESTING {
        return None;
    }
    let mut body = last;
    for at in reversed.len() - run + 1..reversed.len() {
        let operator = reversed[at];
        let CompactNode::Symbol(_, sid) = *arena.node(operator) else {
            return None;
        };
        let op = large_operator_char(arena.str_val(sid))?;
        *arena.node_mut_in_place(operator) = CompactNode::Nary {
            op,
            sub: NodeId::NONE,
            sup: NodeId::NONE,
            body,
            limits: LimitStyle::Default,
        };
        body = operator;
    }
    reversed.truncate(reversed.len() - run);
    Some(body)
}

/// Normalize the nodes of a list in a name: the argument of a function there
/// is no part of the name.
fn normalize_in_name_math(nodes: &mut [MathNode], depth: usize, rules: Rules) {
    let arguments = arguments(nodes.iter().map(role_math));
    for (node, argument) in nodes.iter_mut().zip(arguments) {
        let rules = if argument { rules.beside() } else { rules };
        normalize_node_depth_with_identifiers(node, depth, rules);
    }
}

/// Heap form of [`opens`].
fn opens_math(node: &MathNode, keep_break_groups: bool) -> bool {
    matches!(node, MathNode::Row(children)
        if !is_idotsint_math(children)
            && !children.iter().any(is_declaration_math)
            && !(keep_break_groups && children.contains(&MathNode::LineBreak)))
}

/// Heap form of [`open_groups`].
fn open_groups_math(nodes: &mut Vec<MathNode>, keep_break_groups: bool, all: bool) -> bool {
    if !nodes.iter().any(|node| matches!(node, MathNode::Row(_))) {
        return false;
    }
    let arguments = arguments(nodes.iter().map(role_math));
    let stray = |i: usize, node: &MathNode| !arguments[i] && opens_math(node, keep_break_groups);
    if !nodes.iter().enumerate().any(|(i, node)| stray(i, node)) {
        return false;
    }
    let mut opened = Vec::with_capacity(nodes.len());
    for (i, node) in std::mem::take(nodes).into_iter().enumerate() {
        if !all && !stray(i, &node) {
            opened.push(node);
            continue;
        }
        let mut pending = vec![(node, true)];
        while let Some((node, outer)) = pending.pop() {
            match node {
                MathNode::Row(_) if (outer || all) && opens_math(&node, keep_break_groups) => {
                    if let MathNode::Row(children) = node {
                        pending.extend(children.into_iter().rev().map(|child| (child, false)));
                    }
                },
                node => opened.push(node),
            }
        }
    }
    *nodes = opened;
    true
}

/// The phases of normalization that join the nodes of a flat list.
fn settle_nodes(mut flattened: Vec<MathNode>, rules: Rules) -> Vec<MathNode> {
    // Phase 2b: drop zero-width spaces (see the compact normalizer).
    // (A group here is an argument, or holds something.)
    flattened.retain(|node| matches!(node, MathNode::Row(_)) || !is_zero_space_math(node));

    // Phase 3: merge adjacent Text nodes with the same style, but not into
    // the name or the argument of a function (see `parts_application`).
    let parted = parted_applications_math(&flattened, rules);
    let mut merged = Vec::with_capacity(flattened.len());
    for (at, node) in flattened.into_iter().enumerate() {
        if let MathNode::Text(style, ref text) = node
            && at > 0
            && !parted[at - 1]
            && let Some(MathNode::Text(prev_style, prev_text)) = merged.last_mut()
            && *prev_style == style
        {
            prev_text.push_str(text);
            continue;
        }
        merged.push(node);
    }

    // Phase 3b: merge adjacent Number nodes
    let mut final_nodes = Vec::with_capacity(merged.len());
    let mut number_dots = None;
    let parted = parted_applications_math(&merged, rules);
    for (at, node) in merged.into_iter().enumerate() {
        let node_dots = match &node {
            MathNode::Number(num) => number_decimal_points(num),
            _ => None,
        };
        if let MathNode::Number(ref num) = node
            && at > 0
            && !parted[at - 1]
            && let Some(MathNode::Number(prev_num)) = final_nodes.last_mut()
            && let (Some(previous_dots), Some(node_dots)) = (number_dots, node_dots)
            && previous_dots + node_dots <= 1
        {
            prev_num.push_str(num);
            number_dots = Some(previous_dots + node_dots);
            continue;
        }
        number_dots = node_dots;
        final_nodes.push(node);
    }

    // Phase 3c: merge adjacent ASCII Identifier nodes of an operator's name.
    let merged_ids = if rules.identifiers == Identifiers::Joined {
        let mut merged_ids = Vec::with_capacity(final_nodes.len());
        let parted = parted_applications_math(&final_nodes, rules);
        for (at, node) in final_nodes.into_iter().enumerate() {
            if let MathNode::Identifier(ref text) = node
                && at > 0
                && !parted[at - 1]
                && let Some(MathNode::Identifier(prev_text)) = merged_ids.last_mut()
                && prev_text.is_ascii()
                && text.is_ascii()
            {
                prev_text.push_str(text);
                continue;
            }
            merged_ids.push(node);
        }
        merged_ids
    } else {
        final_nodes
    };

    // Phase 4: an empty-base script leads the next node, after a big
    // operator or a function name too, as in TeX (see
    // `normalize_compact_span`).
    let mut coalesced: Vec<MathNode> = Vec::with_capacity(merged_ids.len());
    for node in merged_ids.into_iter().rev() {
        if is_empty_base_script_math(&node) {
            while coalesced.last().is_some_and(|next| {
                can_take_prescripts_math(next)
                    && !matches!(next, MathNode::Row(_))
                    && is_effectively_empty_math(next)
            }) {
                coalesced.pop();
            }
        }
        if is_empty_base_script_math(&node)
            && coalesced
                .last()
                .is_some_and(|next| can_be_led_math(next, rules))
        {
            let next = coalesced.pop().unwrap_or(MathNode::Row(Vec::new()));
            coalesced.push(lead_math(node, next));
            continue;
        }
        coalesced.push(node);
    }
    coalesced.reverse();
    coalesced
}

/// Adjacent number tokens can be merged only when their concatenation is a
/// token accepted by the LaTeX number parser. Keeping a second decimal point
/// in one node makes the writer emit an ambiguous token that reparses with a
/// different grouping.
pub(crate) fn can_merge_number_text(first: &str, second: &str) -> bool {
    match (number_decimal_points(first), number_decimal_points(second)) {
        (Some(first_dots), Some(second_dots)) => first_dots + second_dots <= 1,
        _ => false,
    }
}

/// Count decimal points in a number token whose text came from a parser or an
/// authored MathML `<mn>`. Non-decimal content stays in its own node and is
/// never merged with neighboring number nodes.
fn number_decimal_points(text: &str) -> Option<usize> {
    let mut dots = 0;
    for byte in text.bytes() {
        if byte == b'.' {
            dots += 1;
        } else if !byte.is_ascii_digit() {
            return None;
        }
    }
    Some(dots)
}

fn is_effectively_empty_math(node: &MathNode) -> bool {
    match node {
        MathNode::Row(children) => children.iter().all(is_effectively_empty_math),
        // Empty styled and color wrappers are transparent when they occur as
        // script arguments. Explicit writable color bases are handled by the
        // separate empty-base predicate below.
        MathNode::Styled(_, children) => children.iter().all(is_effectively_empty_math),
        MathNode::Color { content, .. } => is_effectively_empty_math(content),
        MathNode::Scaled { content, .. } => is_effectively_empty_math(content),
        MathNode::Space(width) | MathNode::ExplicitSpace { width, .. } => width.num == 0,
        MathNode::Subscript { base, sub } => {
            is_effectively_empty_math(base) && is_effectively_empty_math(sub)
        },
        MathNode::Superscript { base, sup } => {
            is_effectively_empty_math(base) && is_effectively_empty_math(sup)
        },
        MathNode::SubSup { base, sub, sup } => {
            is_effectively_empty_math(base)
                && is_effectively_empty_math(sub)
                && is_effectively_empty_math(sup)
        },
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            is_effectively_empty_math(base)
                && pre_sub.as_deref().is_none_or(is_effectively_empty_math)
                && pre_sup.as_deref().is_none_or(is_effectively_empty_math)
        },
        _ => false,
    }
}

/// Collapse a script node whose subscript and/or superscript argument is
/// effectively empty.  This mirrors `flatten_empty_script` for the high-level
/// AST so the two normalization paths stay equivalent.
fn flatten_empty_script_math(node: &mut MathNode) {
    let is_candidate = match node {
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. }
            if is_limit_base_math(base) =>
        {
            false
        },
        MathNode::Subscript { sub, .. } => is_effectively_empty_math(sub),
        MathNode::Superscript { sup, .. } => is_effectively_empty_math(sup),
        MathNode::SubSup { .. } => true,
        _ => false,
    };
    if !is_candidate {
        return;
    }

    // Take ownership via a temporary dummy value so we can inspect and rebuild.
    match std::mem::replace(node, MathNode::Row(vec![])) {
        MathNode::Subscript { base, .. } | MathNode::Superscript { base, .. } => {
            *node = *base;
        },
        MathNode::SubSup { base, sub, sup } => {
            let sub_empty = is_effectively_empty_math(&sub);
            let sup_empty = is_effectively_empty_math(&sup);
            *node = if sub_empty && sup_empty {
                *base
            } else if sub_empty {
                MathNode::Superscript {
                    base,
                    sup: Box::new(*sup),
                }
            } else if sup_empty {
                MathNode::Subscript {
                    base,
                    sub: Box::new(*sub),
                }
            } else {
                MathNode::SubSup { base, sub, sup }
            };
        },
        other => *node = other,
    }
}

fn is_empty_base_script_math(node: &MathNode) -> bool {
    matches!(
        node,
        MathNode::Subscript { base, .. }
            | MathNode::Superscript { base, .. }
            | MathNode::SubSup { base, .. }
            if is_empty_script_base_math(base)
    )
}

/// Whether a heap node is an implicit empty script base. Expressible colors
/// remain explicit atoms even when their content is empty, matching the
/// compact writer's color handling.
fn is_empty_script_base_math(node: &MathNode) -> bool {
    match node {
        MathNode::Row(children) => children.iter().all(is_empty_script_base_math),
        MathNode::Scaled { content, .. } => is_empty_script_base_math(content),
        MathNode::Identifier(name) => name.is_empty(),
        MathNode::Space(width) | MathNode::ExplicitSpace { width, .. } => width.num == 0,
        _ => false,
    }
}

/// Function names whose scripts are limits, set under the name in display
/// style (UTN #28 lists det, gcd, inf, lim, lim inf, lim sup, max, min, Pr
/// and sup).
pub(crate) fn is_limit_function(name: &str) -> bool {
    crate::unicode::symbols::operator_has_limits(name)
        || matches!(
            name,
            "lim inf"
                | "lim sup"
                | "arg\u{2009}max"
                | "arg\u{2009}min"
                | "arg max"
                | "arg min"
                | "inj lim"
                | "proj lim"
        )
}

/// Whether a function name such as sin or lim is spelled `name`.
pub(crate) fn is_function_name(name: &str) -> bool {
    is_limit_function(name) || crate::unicode::symbols::is_operator_command(name)
}

/// Heap form of `is_idotsint_row`.
pub(crate) fn is_idotsint_math(nodes: &[MathNode]) -> bool {
    let is = |node: &MathNode, kind, text: &str| matches!(peel_attributes(node), MathNode::Symbol(k, t) if *k == kind && t == text);
    matches!(nodes, [first, dots, last]
        if is(first, SymbolKind::LargeOp, "\u{222B}")
            && is(dots, SymbolKind::Ordinary, "\u{22EF}")
            && is(last, SymbolKind::LargeOp, "\u{222B}"))
}

/// Whether a node can be the base of leading scripts. Mirrors
/// `can_take_prescripts` for compact nodes.
fn can_take_prescripts_math(node: &MathNode) -> bool {
    match peel_attributes(node) {
        MathNode::PreScripts { .. }
        | MathNode::Symbol(SymbolKind::Close, _)
        | MathNode::Space(_)
        | MathNode::ExplicitSpace { .. }
        | MathNode::StyleSwitch(_)
        | MathNode::SizeSwitch(_)
        | MathNode::LineBreak => false,
        MathNode::Row(children) => !children.iter().any(is_declaration_math),
        _ => true,
    }
}

/// Whether `node`, or what its attributes are on, is a zero-width space or a
/// group that normalization emptied.
fn is_zero_space_math(node: &MathNode) -> bool {
    match peel_attributes(node) {
        MathNode::Space(width) | MathNode::ExplicitSpace { width, .. } => width.num == 0,
        MathNode::Row(nodes) => nodes.is_empty(),
        _ => false,
    }
}

/// The node under typesetting attributes.
fn peel_attributes(mut node: &MathNode) -> &MathNode {
    while let MathNode::Attributed { content, .. } = node {
        node = content;
    }
    node
}

/// Whether an empty-base script becomes a leading script of `next`, or of the
/// first node of a group kept for its line break (see `leading_scripts_on`).
fn can_be_led_math(next: &MathNode, rules: Rules) -> bool {
    match next {
        MathNode::Row(nodes) if nodes.contains(&MathNode::LineBreak) => nodes
            .first()
            .is_some_and(|first| can_be_led_math(first, rules)),
        _ => {
            can_take_prescripts_math(next)
                && !is_empty_base_script_math(next)
                && !(rules.keeps_arguments && applies_to_next_math(next))
        },
    }
}

fn lead_math(script: MathNode, next: MathNode) -> MathNode {
    match next {
        MathNode::Row(mut nodes) if nodes.contains(&MathNode::LineBreak) => {
            if let Some(first) = nodes.first_mut() {
                *first = lead_math(script, std::mem::replace(first, MathNode::Row(Vec::new())));
            }
            MathNode::Row(nodes)
        },
        next => make_prescripts_math(script, next),
    }
}

/// Make an empty-base script a leading script of `base`.
fn make_prescripts_math(script: MathNode, base: MathNode) -> MathNode {
    let (pre_sub, pre_sup) = match script {
        MathNode::Subscript { sub, .. } => (Some(sub), None),
        MathNode::Superscript { sup, .. } => (None, Some(sup)),
        MathNode::SubSup { sub, sup, .. } => (Some(sub), Some(sup)),
        other => return MathNode::Row(vec![other, base]),
    };
    MathNode::PreScripts {
        base: Box::new(base),
        pre_sub,
        pre_sup,
    }
}

fn normalize_node_depth_with_identifiers(node: &mut MathNode, depth: usize, rules: Rules) {
    // Stop recursing if AST is pathologically deep
    if depth > super::MAX_AST_DEPTH {
        return;
    }
    let d = depth + 1;
    match node {
        // What carries attributes stays apart from its neighbours. It is no
        // level of its own, as in `check_node_depth`.
        MathNode::Attributed { content, .. } => {
            let nested = matches!(**content, MathNode::Attributed { .. });
            let depth = if nested { d } else { depth };
            normalize_node_depth_with_identifiers(content, depth, rules);
        },
        MathNode::Row(children) => {
            normalize_nodes_depth_with_identifiers(children, d, rules);
            // Unwrap single-child Row, except for an empty declaration group:
            // `{"\scriptstyle"}` must not leak into the following sibling.
            if children.len() == 1
                && !children.first().is_some_and(is_declaration_math)
                && let Some(child) = children.pop()
            {
                *node = child;
            }
        },

        MathNode::Fenced { content, .. }
            if matches!(content.as_slice(), [FencedItem::Element(MathNode::Row(group))]
                if matches!(group.as_slice(), [fraction] if is_fence_sized_fraction_math(fraction))) =>
        {
            // The group keeps the fences from being the fraction's own (see
            // `fenced_group_fraction`).
            if let [FencedItem::Element(MathNode::Row(group))] = content.as_mut_slice() {
                normalize_node_depth_with_identifiers(&mut group[0], d + 1, rules);
            }
        },

        MathNode::Fenced { content, .. } => {
            // As in the compact normalizer, what is between middle delimiters
            // is a row.
            let mut items = Vec::with_capacity(content.len());
            let mut row = Vec::new();
            for item in content.drain(..) {
                match item {
                    FencedItem::Element(node) => row.push(node),
                    middle => {
                        normalize_nodes_depth_with_identifiers(&mut row, d, rules);
                        items.extend(row.drain(..).map(FencedItem::Element));
                        items.push(middle);
                    },
                }
            }
            normalize_nodes_depth_with_identifiers(&mut row, d, rules);
            items.extend(row.into_iter().map(FencedItem::Element));
            *content = items;
        },

        MathNode::Subscript { base, sub } => {
            normalize_node_depth_with_identifiers(base, d, rules);
            normalize_node_depth_with_identifiers(sub, d, rules.beside());
            flatten_empty_script_math(node);
        },
        MathNode::Superscript { base, sup } => {
            normalize_node_depth_with_identifiers(base, d, rules);
            normalize_node_depth_with_identifiers(sup, d, rules.beside());
            flatten_empty_script_math(node);
        },
        MathNode::SubSup { base, sub, sup } => {
            normalize_node_depth_with_identifiers(base, d, rules);
            normalize_node_depth_with_identifiers(sub, d, rules.beside());
            normalize_node_depth_with_identifiers(sup, d, rules.beside());
            flatten_empty_script_math(node);
        },
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            normalize_node_depth_with_identifiers(base, d, rules);
            if let Some(s) = pre_sub {
                normalize_node_depth_with_identifiers(s, d, rules.beside());
            }
            if let Some(s) = pre_sup {
                normalize_node_depth_with_identifiers(s, d, rules.beside());
            }
        },

        MathNode::Overscript { base, over, .. } => {
            normalize_node_depth_with_identifiers(base, d, rules);
            normalize_node_depth_with_identifiers(over, d, rules.beside());
        },
        MathNode::Underscript { base, under, .. } => {
            normalize_node_depth_with_identifiers(base, d, rules);
            normalize_node_depth_with_identifiers(under, d, rules.beside());
        },
        MathNode::UnderOver {
            base, under, over, ..
        } => {
            normalize_node_depth_with_identifiers(base, d, rules);
            normalize_node_depth_with_identifiers(under, d, rules.beside());
            normalize_node_depth_with_identifiers(over, d, rules.beside());
        },

        MathNode::Fraction { num, den, .. } => {
            normalize_node_depth_with_identifiers(num, d, rules.beside());
            normalize_node_depth_with_identifiers(den, d, rules.beside());
        },
        MathNode::Sqrt(inner) => {
            normalize_node_depth_with_identifiers(inner, d, rules);
        },
        MathNode::Root { index, radicand } => {
            normalize_node_depth_with_identifiers(index, d, rules.beside());
            normalize_node_depth_with_identifiers(radicand, d, rules);
        },

        MathNode::Nary { sub, sup, body, .. } => {
            if let Some(s) = sub {
                normalize_node_depth_with_identifiers(s, d, rules.beside());
            }
            if let Some(s) = sup {
                normalize_node_depth_with_identifiers(s, d, rules.beside());
            }
            normalize_node_depth_with_identifiers(body, d, rules.beside());
        },

        MathNode::Accent { base, .. } => {
            normalize_node_depth_with_identifiers(base, d, rules);
        },

        MathNode::Array { rows, .. }
        | MathNode::Matrix { rows, .. }
        | MathNode::NativeArray { rows, .. } => {
            for row in rows.iter_mut() {
                for cell in row.iter_mut() {
                    normalize_array_cell_math(cell, d, rules.beside());
                }
            }
        },
        MathNode::AlignedCell { content, .. } | MathNode::SpannedCell { content, .. } => {
            // Preserve identifier atom boundaries while retaining every other
            // normalization phase for the cell's math list.
            match content.as_mut() {
                MathNode::Row(children) => {
                    normalize_nodes_depth_with_identifiers(children, d, rules);
                },
                node => normalize_node_depth_with_identifiers(node, d, rules),
            }
        },

        MathNode::Phantom(inner, _)
        | MathNode::Boxed { content: inner, .. }
        | MathNode::Actuarial { content: inner, .. } => {
            normalize_node_depth_with_identifiers(inner, d, rules);
        },
        MathNode::Reflect { content: inner, .. } => {
            normalize_node_depth_with_identifiers(inner, d, rules)
        },
        MathNode::Cancel { content, .. } => {
            normalize_node_depth_with_identifiers(content, d, rules);
        },
        MathNode::Scaled { content, .. } | MathNode::RaiseBox { content, .. } => {
            normalize_node_depth_with_identifiers(content, d, rules);
        },
        MathNode::Styled(_, children) => {
            normalize_nodes_depth_with_identifiers(children, d, rules);
            // The font command's braces scope a lone style group (see the
            // compact normalizer).
            if let [MathNode::Row(inner)] = children.as_mut_slice()
                && inner.iter().any(is_declaration_math)
            {
                *children = std::mem::take(inner);
            }
        },
        MathNode::Color { content, .. } => normalize_node_depth_with_identifiers(content, d, rules),
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            normalize_node_depth_with_identifiers(display, d, rules);
            normalize_node_depth_with_identifiers(text, d, rules);
            normalize_node_depth_with_identifiers(script, d, rules);
            normalize_node_depth_with_identifiers(script_script, d, rules);
        },
        MathNode::MathAtom { content, .. } => {
            normalize_node_depth_with_identifiers(content, d, rules);
        },
        MathNode::StructuredOperator { content, .. } => {
            normalize_node_depth_with_identifiers(content, d, rules.in_name());
        },
        // The command itself is kept as written; its argument groups are
        // normalized as groups, never merged into each other or the row.
        MathNode::UndefinedCommand { arguments, .. } => {
            for argument in arguments {
                normalize_nodes_depth_with_identifiers(argument, d, rules);
            }
        },

        // Leaf nodes: nothing to normalize
        MathNode::Number(_)
        | MathNode::Identifier(_)
        | MathNode::Operator(_)
        | MathNode::Symbol(_, _)
        | MathNode::Text(_, _)
        | MathNode::Space(_)
        | MathNode::ExplicitSpace { .. }
        | MathNode::Rule { .. }
        | MathNode::StyleSwitch(_)
        | MathNode::SizeSwitch(_)
        | MathNode::LineBreak => {},
    }
}

// ── Compact arena-based normalization ──────────────────────────────────

/// Normalize a compact expression in place.
///
/// Same semantics as `normalize_expr`: flatten nested Rows, unwrap
/// single-child Rows, merge adjacent Text nodes, remove empty Rows.
/// Operates directly on the arena — dead nodes become unreachable garbage.
///
/// # Errors
///
/// [`Error::LimitExceeded`](crate::Error::LimitExceeded) with
/// [`LimitKind::ListLength`](crate::LimitKind::ListLength) when flattening
/// nested rows would give one node more children than the arena can store,
/// or [`LimitKind::ArenaSize`](crate::LimitKind::ArenaSize) when the arena
/// would outgrow its 32-bit indices.
///
/// Cycles and out-of-bounds node, span, or string references return
/// [`crate::Error::Unsupported`]. Normalization updates the input only on success.
pub fn normalize_compact_expr(expr: &mut CompactExpr) -> crate::error::Result<()> {
    // Validate every stored node and arena reference before normalization can
    // mutate anything. Work on a clone so a fallible normalization (for
    // example, flattening a list past an arena limit) also leaves the caller's
    // expression untouched on error.
    let graph = super::validate_compact_graph(&expr.arena, expr.roots, super::MAX_AST_DEPTH, None)?;
    let mut normalized = tree_for_rewrite(expr, graph.shared)?;
    // The rewrite of a checked tree is a tree within the same limits, so it
    // needs no second check.
    normalize_compact_expr_trusted(&mut normalized)?;
    *expr = normalized;
    Ok(())
}

/// Rewrites can attach one sibling beneath another. On a DAG, editing an
/// aliased child in place could change another occurrence or create a cycle.
/// Copy *after* bounding the expansion, preserving attributes and provenance.
pub(crate) fn tree_for_rewrite(expr: &CompactExpr, shared: bool) -> crate::Result<CompactExpr> {
    let mut tree = expr.clone();
    if shared {
        tree.arena.clear_node_limit();
        tree.roots = tree.arena.copy_span(tree.roots);
        tree.arena.check_limits()?;
    }
    Ok(tree)
}

/// Normalize a compact expression whose arena has already been validated by
/// an internal parser or conversion boundary.
///
/// This is crate-private deliberately: unlike [`normalize_compact_expr`], it
/// does not scan unreachable arena slots or clone the expression. Callers must
/// establish that all handles, spans and strings are valid before using it.
pub(crate) fn normalize_compact_expr_trusted(expr: &mut CompactExpr) -> crate::error::Result<()> {
    settle_blank_limits(&mut expr.arena, expr.roots);
    expr.roots = normalize_compact_span(&mut expr.arena, expr.roots, 0).map_err(|error| *error)?;
    expr.roots = open_lone_group(&expr.arena, expr.roots);
    expr.drop_unreachable_attrs();
    expr.arena.check_limits()
}

/// [`normalize_compact_expr`] without merging the letters of operators' names,
/// on the way from and to MTEF.
pub(crate) fn normalize_compact_expr_keeping_identifiers(
    expr: &mut CompactExpr,
) -> crate::error::Result<()> {
    settle_blank_limits(&mut expr.arena, expr.roots);
    expr.roots = normalize_compact_span_with_identifiers(
        &mut expr.arena,
        expr.roots,
        0,
        Rules {
            identifiers: Identifiers::Apart,
            keeps_arguments: false,
            leading_only: false,
            keeps_spacing_groups: false,
        },
    )
    .map_err(|error| *error)?;
    expr.roots = open_lone_group(&expr.arena, expr.roots);
    expr.drop_unreachable_attrs();
    expr.arena.check_limits()
}

/// Attach scripts that were parsed with an implicit empty base to the node
/// they lead, without changing the reader's other grouping or token-boundary
/// decisions. Parse-once writers use this semantic pass so their output agrees
/// with the one-shot conversion on leading scripts while retaining their
/// established spelling for harmless structural differences.
pub(crate) fn normalize_compact_expr_leading_scripts(
    expr: &mut CompactExpr,
) -> crate::error::Result<()> {
    settle_blank_limits(&mut expr.arena, expr.roots);
    expr.roots = normalize_compact_span_with_identifiers(
        &mut expr.arena,
        expr.roots,
        0,
        Rules {
            leading_only: true,
            ..Rules::DEFAULT
        },
    )
    .map_err(|error| *error)?;
    expr.arena.check_limits()
}

/// Inspect only reachable scripts. Dead slots can point into arbitrarily
/// deep or heavily shared subgraphs outside the roots' expansion budget.
pub(crate) fn compact_has_empty_base_script(expr: &CompactExpr) -> bool {
    use super::visit::trusted::{CompactVisitor, walk_compact_node};
    struct Finder(bool);
    impl CompactVisitor for Finder {
        fn visit_node(&mut self, arena: &AstArena, id: NodeId) {
            if self.0 {
                return;
            }
            if let CompactNode::Subscript { base, .. }
            | CompactNode::Superscript { base, .. }
            | CompactNode::SubSup { base, .. } = *arena.node(id)
                && is_empty_script_base(arena, base)
            {
                self.0 = true;
                return;
            }
            walk_compact_node(self, arena, id);
        }
    }
    let mut finder = Finder(false);
    finder.visit_expr(expr);
    finder.0
}

/// Whether the markup writers write a heap tree by the compact route: it
/// holds a script whose base is effectively empty, which that route
/// normalizes, or the `\Arrowvert` delimiter (U+2225), which it writes as
/// the double bar (see `writer::arrowvert_as_double_bar`), or, for a writer
/// that passes `attributes`, a node with attributes. One walk answers all,
/// and stops at the first. The tree's depth must have been checked.
pub(crate) fn math_expr_needs_compact_write(expr: &MathExpr, attributes: bool) -> bool {
    /// `\Arrowvert` as a delimiter (`latex::parse::ARROWVERT_DOUBLE`).
    const ARROWVERT_DELIMITER: &str = "\u{2225}";
    struct Finder {
        found: bool,
        attributes: bool,
    }
    impl crate::ast::visit::trusted::Visitor for Finder {
        fn visit_node(&mut self, node: &MathNode) {
            if self.found {
                return;
            }
            self.found = match node {
                MathNode::Subscript { base, .. }
                | MathNode::Superscript { base, .. }
                | MathNode::SubSup { base, .. } => is_empty_script_base_math(base),
                MathNode::Fenced { open, close, .. } => {
                    open == ARROWVERT_DELIMITER || close == ARROWVERT_DELIMITER
                },
                MathNode::Symbol(
                    SymbolKind::Fence | SymbolKind::Open | SymbolKind::Close,
                    text,
                ) => text == ARROWVERT_DELIMITER,
                MathNode::Attributed { .. } => self.attributes,
                _ => false,
            };
            crate::ast::visit::trusted::walk_node(self, node);
        }

        fn visit_fenced_separator(&mut self, separator: &str) {
            self.found |= separator == ARROWVERT_DELIMITER;
        }
    }
    let mut finder = Finder {
        found: false,
        attributes,
    };
    crate::ast::visit::trusted::Visitor::visit_expr(&mut finder, expr);
    finder.found
}

/// [`normalize_compact_expr`] on the way to markup (MathML, OMML and
/// UnicodeMath), which writes a group of one node.
pub(crate) fn normalize_compact_expr_for_markup(
    expr: &mut CompactExpr,
) -> crate::error::Result<()> {
    settle_blank_limits(&mut expr.arena, expr.roots);
    // Scoping is skipped in an arena without a switch or color.
    debug_assert!(
        expr.arena.has_switches() || !expr.arena.scan_switches(),
        "a style switch, size switch or color is in the arena but was not counted"
    );
    expr.roots = normalize_compact_span_with_identifiers(
        &mut expr.arena,
        expr.roots,
        0,
        Rules {
            keeps_spacing_groups: true,
            ..Rules::DEFAULT
        },
    )
    .map_err(|error| *error)?;
    expr.roots = open_lone_group(&expr.arena, expr.roots);
    expr.drop_unreachable_attrs();
    expr.arena.check_limits()
}

/// [`normalize_compact_expr`] on the way to LaTeX, which has no argument of a
/// function: a group there would be an atom, with the spacing of one.
pub(crate) fn normalize_compact_expr_opening_arguments(
    expr: &mut CompactExpr,
) -> crate::error::Result<()> {
    settle_blank_limits(&mut expr.arena, expr.roots);
    expr.roots = normalize_compact_span_with_identifiers(
        &mut expr.arena,
        expr.roots,
        0,
        Rules {
            keeps_arguments: false,
            ..Rules::DEFAULT
        },
    )
    .map_err(|error| *error)?;
    expr.roots = open_lone_group(&expr.arena, expr.roots);
    expr.drop_unreachable_attrs();
    expr.arena.check_limits()
}

/// Normalize a span of child nodes. Returns a (possibly new) span.
fn normalize_compact_span(arena: &mut AstArena, span: NodeSpan, depth: usize) -> Step<NodeSpan> {
    normalize_compact_span_with_identifiers(arena, span, depth, Rules::DEFAULT)
}

fn normalize_compact_span_with_identifiers(
    arena: &mut AstArena,
    span: NodeSpan,
    depth: usize,
    rules: Rules,
) -> Step<NodeSpan> {
    normalize_span_keeping_breaks(arena, span, depth, rules, false)
}

/// The span normalization. With `keep_break_groups` (a table cell list), a
/// group that holds a line break is neither flattened nor unwrapped: in the
/// cell list the `\\` would be a row separator, which
/// `normalize_array_cell` replaces with a space.
fn normalize_span_keeping_breaks(
    arena: &mut AstArena,
    span: NodeSpan,
    depth: usize,
    rules: Rules,
    keep_break_groups: bool,
) -> Step<NodeSpan> {
    crate::error::request_checkpoint(1)?;
    if depth > super::MAX_AST_DEPTH {
        return Ok(span);
    }
    // A list is no level of its own: its node is, as `validate_compact_depth`
    // counts.
    let d = depth;

    // Phase 1: recursively normalize each child node.
    // Collect IDs first to avoid borrow conflicts with arena.
    let mut child_ids: SmallVec<[NodeId; 8]> = arena.children(span).into();
    // Groups whose operator takes a body here (see `operator_group`).
    // A lone group opens (`open_lone_group`); an empty row is nothing.
    let lone = child_ids
        .iter()
        .filter(|&&id| !matches!(*arena.node(id), CompactNode::Row(span) if span.is_empty()))
        .nth(1)
        .is_none();
    let operator_groups: SmallVec<[(NodeId, bool); 2]> = if rules.leading_only || lone {
        SmallVec::new()
    } else {
        child_ids
            .iter()
            .copied()
            .filter(|&id| holds_operator_with_more(arena, id))
            .map(|id| (id, holds_operator_without_body(arena, id)))
            .collect()
    };
    if rules.identifiers == Identifiers::Joined {
        normalize_in_name(arena, &child_ids, d, rules)?;
    } else {
        for &id in &child_ids {
            match *arena.node(id) {
                // Phase 2 decides whether a group of one node opens.
                CompactNode::Row(span) if rules.keeps_spacing_groups && !rules.leading_only => {
                    crate::error::request_checkpoint(1)?;
                    if d <= super::MAX_AST_DEPTH {
                        normalize_row_node(arena, id, span, d + 1, rules, false, false)?;
                    }
                },
                _ => normalize_compact_node_with_identifiers(arena, id, d, rules)?,
            }
        }
    }

    for &(id, took_body) in &operator_groups {
        operator_group(arena, id, took_body);
    }

    // Markup scopes each style switch's run (`<mstyle>`): decide on that.
    // A formula without a switch or color has none to scope.
    if rules.keeps_spacing_groups
        && !rules.leading_only
        && !keep_break_groups
        && arena.has_switches()
        && let Some(scoped) = scope_style_runs(arena, &child_ids)?
    {
        child_ids = scoped;
    }

    // Phase 2: flatten Rows and remove empty Rows.
    // Re-read nodes because Phase 1 may have replaced them in place.
    // Keep the Row produced by `\idotsint` intact: the writer recognizes that
    // specific triple and emits the stable `\idotsint` command. Flattening it
    // into separate `\int \cdots \int` nodes (e.g. inside `\left\langle ...
    // \right\rangle`) makes the triple unrecognizable across a round-trip.
    let mut flattened: SmallVec<[NodeId; 8]> = SmallVec::new();
    if rules.leading_only {
        flattened.extend(child_ids.iter().copied());
    } else {
        for &id in &child_ids {
            match *arena.node(id) {
                CompactNode::Row(_)
                    if rules.keeps_arguments
                        && flattened
                            .last()
                            .is_some_and(|&last| applies_to_next(arena, last)) =>
                {
                    flattened.push(id);
                },
                // An empty group after a function's name is no argument: the
                // MathML writer marks no application across it.
                CompactNode::Row(_) if no_argument(arena, flattened.last().copied(), id, rules) => {
                    flattened.push(id);
                },
                CompactNode::Row(inner) if inner.is_empty() => {
                    // Remove empty Row: one also stands for what writes
                    // nothing (`\relax`, a dropped color).
                },
                CompactNode::Row(inner) if is_idotsint_row(arena, inner) => {
                    flattened.push(id);
                },
                CompactNode::Row(inner) if has_direct_declaration(arena, inner) => {
                    // Explicit groups containing a style declaration must remain
                    // grouped so the declaration cannot leak into following
                    // siblings when LaTeX is written back.
                    flattened.push(id);
                },
                CompactNode::Row(inner)
                    if keep_break_groups && has_direct_newline(arena, inner) =>
                {
                    flattened.push(id);
                },
                CompactNode::Row(inner) if !opens_plainly(arena, inner) => {
                    // TeX sets the group as an atom of its own.
                    flattened.push(id);
                },
                CompactNode::Row(inner) => {
                    // Flatten: inline inner children
                    for &inner_id in arena.children(inner) {
                        flattened.push(inner_id);
                    }
                },
                _ => flattened.push(id),
            }
        }
    }

    let mut settled = settle_list(arena, flattened, rules)?;
    if !rules.leading_only {
        attach_operator_bodies(arena, &mut settled);
        merge_into_bodies(arena, &mut settled, rules)?;
    }
    let (mut all, mut passes) = (false, 0);
    while !rules.leading_only
        && rules.keeps_arguments
        && open_groups(arena, &mut settled, keep_break_groups, all, rules)
    {
        if rules.identifiers == Identifiers::Joined {
            // In a name what was in an argument is now in the name.
            normalize_in_name(arena, &settled, d, rules)?;
        }
        settled = settle_list(arena, settled, rules)?;
        if all {
            break;
        }
        passes += 1;
        all = passes == OPENING_PASSES;
    }
    Ok(arena.push_children(&settled)?)
}

/// Normalize the nodes of a list in a name: the argument of a function there
/// is no part of the name.
fn normalize_in_name(arena: &mut AstArena, ids: &[NodeId], depth: usize, rules: Rules) -> Step<()> {
    let arguments = arguments(ids.iter().map(|&id| role(arena, id)));
    for (&id, argument) in ids.iter().zip(arguments) {
        let rules = if argument { rules.beside() } else { rules };
        normalize_compact_node_with_identifiers(arena, id, depth, rules)?;
    }
    Ok(())
}

/// How often groups that are no arguments are opened before all are.
const OPENING_PASSES: usize = 4;

/// What a node is to the applications of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Application,
    /// A middle delimiter is neither a name nor an argument.
    Middle,
    /// An empty group is no name: normalization drops it. `{}` is a name,
    /// an atom, which the OMML writer writes as an empty box.
    Empty,
    /// A zero space is nothing: normalization drops it. A style switch is
    /// no atom (MathML's `mstyle` is transparent): what is before it is the
    /// name, as the OMML writer pairs them.
    Nothing,
    Other,
}

/// Whether `id` is TeX's empty ordinary atom, `{}` (`\mathord{}`). An empty
/// row alone is nothing (`\relax`).
pub(crate) fn is_empty_ordinary(arena: &AstArena, id: NodeId) -> bool {
    is_empty_ordinary_node(arena, arena.node(id))
}

/// [`is_empty_ordinary`] of a node already looked up.
#[inline]
pub(crate) fn is_empty_ordinary_node(arena: &AstArena, node: &CompactNode) -> bool {
    matches!(*node, CompactNode::MathAtom {
        atom_type: MathAtomType::Ord,
        content,
    } if matches!(*arena.node(content), CompactNode::Row(span) if span.is_empty()))
}

fn role(arena: &AstArena, id: NodeId) -> Role {
    match *arena.node(id) {
        CompactNode::Middle(_) => Role::Middle,
        CompactNode::StyleSwitch(_) => Role::Nothing,
        CompactNode::Row(span) if span.is_empty() => Role::Empty,
        CompactNode::Space(width) if width == Rational::zero() => Role::Nothing,
        _ if applies_to_next(arena, id) => Role::Application,
        _ => Role::Other,
    }
}

/// Heap form of [`role`].
fn role_math(node: &MathNode) -> Role {
    match node {
        MathNode::StyleSwitch(_) => Role::Nothing,
        MathNode::Row(nodes) if nodes.is_empty() => Role::Empty,
        node if is_zero_space_math(node) => Role::Nothing,
        node if applies_to_next_math(node) => Role::Application,
        _ => Role::Other,
    }
}

/// Which nodes of a list are the argument of a function: they are paired from
/// left to right, as the OMML writer writes them. An application that is first
/// has no function; one after an argument (`f⁡g⁡x`) applies the application
/// before it.
fn arguments(roles: impl Iterator<Item = Role>) -> SmallVec<[bool; 8]> {
    let roles: SmallVec<[Role; 8]> = roles.collect();
    let mut found: SmallVec<[bool; 8]> = smallvec::smallvec![false; roles.len()];
    // What is something, with where it is.
    let at: SmallVec<[(usize, Role); 8]> = roles
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, role)| role != Role::Nothing)
        .collect();
    let mut i = 0;
    while i < at.len() {
        let name = !matches!(at[i].1, Role::Middle | Role::Empty);
        if name
            && at
                .get(i + 1)
                .is_some_and(|&(_, role)| role == Role::Application)
        {
            // An application is the name of one after it (`f⁡x⁡y`), as
            // the OMML writer nests them.
            if let Some(&(argument, role)) = at.get(i + 2) {
                found[argument] = role != Role::Middle;
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    found
}

/// Whether a node is a group that may be opened into the list it is in.
fn opens(arena: &AstArena, id: NodeId, keep_break_groups: bool) -> bool {
    matches!(*arena.node(id), CompactNode::Row(span)
        if !is_idotsint_row(arena, span)
            && !has_direct_declaration(arena, span)
            && !(keep_break_groups && has_direct_newline(arena, span))
            && opens_plainly(arena, span))
}

/// Whether a group of `span` opens into its list as TeX would set it: it
/// holds nothing, or ordinary atoms and spaces, which space alike in a group
/// and beside its neighbours, and no `\middle` that would become the
/// enclosing fence's. A group of one leading-script node is
/// that node: the LaTeX writer spells it as a group (`{{}_{a}\sum}`).
/// Anything else TeX sets as an atom of its own, and it stays a group.
/// Opening may only let a font kern apply across its edges.
fn opens_plainly(arena: &AstArena, span: NodeSpan) -> bool {
    let children = arena.children(span);
    match children {
        [] => true,
        [only] if matches!(*arena.node(*only), CompactNode::PreScripts { .. }) => {
            !is_classed_prescripts(arena, *only)
        },
        // Glue between atoms leaves their spacing as it is; a group of
        // spaces alone is an atom of its own.
        _ => {
            children
                .iter()
                .all(|&id| is_space_node(arena, id) || is_ordinary(arena, id, 0))
                && !children.iter().all(|&id| is_space_node(arena, id))
        },
    }
}

fn is_space_node(arena: &AstArena, id: NodeId) -> bool {
    matches!(*arena.node(id), CompactNode::Space(_))
}

/// Whether `id` is an ordinary atom in every style: no switch, space, group,
/// style choice or `\middle`; a font change only of such atoms; a script
/// only on one. An invisible operator is written `\mathord{}`, and a color
/// as one atom.
pub(crate) fn is_ordinary(arena: &AstArena, id: NodeId, depth: usize) -> bool {
    use crate::ast::atoms::{AtomType, classify_node_c_in, is_invisible};
    use crate::ast::style::MathStyle;
    if depth > 8 {
        return false;
    }
    match *arena.node(id) {
        // The writer also spells a brace's opposite-side limit as this
        // stack. Keep surrounding groups on both readings of that spelling.
        CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } if crate::ast::atoms::opposite_brace_label(arena, content) => false,
        CompactNode::Identifier(_) | CompactNode::Number(_) => true,
        CompactNode::Styled(_, span) => {
            let children = arena.children(span);
            !children.is_empty()
                && children
                    .iter()
                    .all(|&child| is_ordinary(arena, child, depth + 1))
        },
        // A lone operator glyph with side scripts is written in a group
        // (`{\sum}^{2}`), and so are a stack and leading scripts under scripts
        // (see `atoms::scripts_group_their_base`).
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
            if matches!(
                *arena.node(base),
                CompactNode::Symbol(SymbolKind::LargeOp, _)
            ) || crate::ast::atoms::scripts_group_their_base(arena, base) =>
        {
            true
        },
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
        | CompactNode::PreScripts { base, .. } => match *arena.node(base) {
            // A group base is an atom; an empty one leads what follows. A
            // switch is written as a group.
            CompactNode::Row(span) => !span.is_empty(),
            CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_) => true,
            _ => is_ordinary(arena, base, depth + 1),
        },
        CompactNode::StyleSwitch(_)
        | CompactNode::SizeScale(_)
        | CompactNode::Space(_)
        | CompactNode::Newline
        | CompactNode::Row(_)
        | CompactNode::MathChoice { .. }
        | CompactNode::Middle(_) => false,
        // Written `{}`, an empty ordinary atom.
        CompactNode::Symbol(_, text) if is_invisible(arena.str_val(text)) => true,
        // amsmath's `\colon` begins with an empty punctuation atom.
        CompactNode::Symbol(SymbolKind::Punctuation, text) if arena.str_val(text) == ":" => false,
        // Written as one atom: a color group (`{\color{red}+}`), or, where its
        // color is dropped, `\mathord{\{}`.
        CompactNode::Color { .. } => true,
        _ => classify_node_c_in(arena, id, MathStyle::Text) == AtomType::Ord,
    }
}

/// Whether `id` is an empty group after the function's name `previous`,
/// which markup keeps: it is no argument, and the MathML writer marks no
/// application across it.
fn no_argument(arena: &AstArena, previous: Option<NodeId>, id: NodeId, rules: Rules) -> bool {
    rules.keeps_spacing_groups
        && matches!(*arena.node(id), CompactNode::Row(span) if span.is_empty())
        && previous.is_some_and(|previous| names_a_function(arena, previous))
}

/// Whether `id` is a function's name, scripted or not, which what follows
/// may be the argument of.
fn names_a_function(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Operator { .. } => true,
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. }
        | CompactNode::Underscript { base, .. }
        | CompactNode::Overscript { base, .. }
        | CompactNode::UnderOver { base, .. } => {
            matches!(*arena.node(base), CompactNode::Operator { .. })
        },
        _ => false,
    }
}

/// The list `ids` with each style switch's run, up to the next one, made a
/// group of its own, as markup writes it (`<mstyle>`) and reads it back, and
/// without the switches, and colors, that have no atom after them. `None`
/// when that is the list as it is.
fn scope_style_runs(arena: &mut AstArena, ids: &[NodeId]) -> Step<Option<SmallVec<[NodeId; 8]>>> {
    // (A color switch with nothing after it colors an empty group.)
    let declaration = |arena: &AstArena, id: NodeId| match *arena.node(id) {
        CompactNode::Color { content, .. } => {
            matches!(*arena.node(content), CompactNode::Row(span) if span.is_empty())
        },
        node => is_declaration(node),
    };
    // A list without a switch or empty color is as it is.
    if !ids.iter().any(|&id| declaration(arena, id)) {
        return Ok(None);
    }
    let Some(last) = ids.iter().rposition(|&id| !declaration(arena, id)) else {
        // Switches alone switch nothing.
        return Ok((!ids.is_empty()).then(SmallVec::new));
    };
    // What a script without a base leads is decided on the list as it is.
    if ids.iter().any(|&id| is_empty_base_script(arena, id)) {
        return Ok(None);
    }
    let trimmed = &ids[..=last];
    let is_style =
        |arena: &AstArena, id: NodeId| matches!(*arena.node(id), CompactNode::StyleSwitch(_));
    let first = trimmed.iter().position(|&id| is_style(arena, id));
    // A switch before a line ends at the line's end in a table cell only.
    let lines = || {
        trimmed
            .iter()
            .any(|&id| matches!(*arena.node(id), CompactNode::Newline))
    };
    let Some(first) = first.filter(|_| !lines()) else {
        return Ok((trimmed.len() < ids.len()).then(|| SmallVec::from_slice(trimmed)));
    };
    let starts: SmallVec<[usize; 4]> = (first..trimmed.len())
        .filter(|&at| is_style(arena, trimmed[at]))
        .collect();
    let empty = |arena: &AstArena, run: &[NodeId]| run.iter().all(|&id| declaration(arena, id));
    let mut scoped: SmallVec<[NodeId; 8]> = SmallVec::from_slice(&trimmed[..first]);
    if first == 0 && starts.len() == 1 {
        // A list that is one run already is that scope.
        scoped.extend_from_slice(trimmed);
    } else {
        for (index, &start) in starts.iter().enumerate() {
            let end = starts.get(index + 1).copied().unwrap_or(trimmed.len());
            let run = &trimmed[start..end];
            if empty(arena, run) {
                continue;
            }
            let span = arena.push_children(run)?;
            scoped.push(arena.push_node(CompactNode::Row(span)));
        }
    }
    Ok((scoped.as_slice() != ids).then_some(scoped))
}

/// Open the groups of a list that are nobody's argument. With `all`, open every
/// group if there is such a one. Returns whether there was.
fn open_groups(
    arena: &AstArena,
    ids: &mut SmallVec<[NodeId; 8]>,
    keep_break_groups: bool,
    all: bool,
    rules: Rules,
) -> bool {
    let is_row = |id: &NodeId| matches!(*arena.node(*id), CompactNode::Row(_));
    if !ids.iter().any(is_row) {
        return false;
    }
    let arguments = arguments(ids.iter().map(|&id| role(arena, id)));
    let stray = |i: usize, id: NodeId| {
        !arguments[i]
            && opens(arena, id, keep_break_groups)
            && !no_argument(arena, ids[..i].last().copied(), id, rules)
    };
    if !ids.iter().enumerate().any(|(i, &id)| stray(i, id)) {
        return false;
    }
    let mut opened: SmallVec<[NodeId; 8]> = SmallVec::new();
    let mut pending: SmallVec<[(NodeId, bool); 8]> = SmallVec::new();
    for (i, &id) in ids.iter().enumerate() {
        if !all && !stray(i, id) {
            opened.push(id);
            continue;
        }
        pending.push((id, true));
        while let Some((id, outer)) = pending.pop() {
            match *arena.node(id) {
                CompactNode::Row(span)
                    if (outer || all)
                        && opens(arena, id, keep_break_groups)
                        && !no_argument(arena, opened.last().copied(), id, rules) =>
                {
                    pending.extend(arena.children(span).iter().rev().map(|&id| (id, false)));
                },
                _ => opened.push(id),
            }
        }
    }
    *ids = opened;
    true
}

/// The phases of normalization that join the nodes of a flat list.
fn settle_list(
    arena: &mut AstArena,
    flattened: SmallVec<[NodeId; 8]>,
    rules: Rules,
) -> Step<SmallVec<[NodeId; 8]>> {
    // Phase 2b: drop zero-width spacing nodes. They produce no visible output
    // (e.g. a malformed/empty `\kern` or `\hspace{}`) and their presence can
    // block merges, suppress script attachment, or create/destroy separator
    // spaces in the writer.
    let splayed: SmallVec<[NodeId; 8]> = if rules.leading_only
        || !flattened
            .iter()
            .any(|&id| matches!(*arena.node(id), CompactNode::Space(r) if r == Rational::zero()))
    {
        flattened
    } else {
        flattened
            .into_iter()
            .filter(
                |&id| !matches!(*arena.node(id), CompactNode::Space(r) if r == Rational::zero()),
            )
            .collect()
    };

    // Phase 3: merge adjacent Text nodes with the same style.
    // Phase 3b: merge adjacent Number nodes.
    // Phase 3c: merge adjacent ASCII Identifier nodes of an operator's name.
    // Non-ASCII ones are not merged because the LaTeX writer may emit the first
    // character as a `\command`, which cannot absorb subsequent characters
    // stably.
    //
    // Each run is collected first and its string interned once, so merging
    // stays linear in the length of the run.
    let merged_ids = if rules.leading_only {
        splayed
    } else {
        let parts = rules.keeps_arguments;
        let merged = merge_runs(arena, splayed, parts, |_, node| match node {
            CompactNode::Text(style, sid) => Some((MergeKind::Text(style), sid)),
            _ => None,
        });
        let final_nodes = merge_runs(arena, merged, parts, |_, node| match node {
            CompactNode::Number(sid) => Some((MergeKind::Number, sid)),
            _ => None,
        });
        if rules.identifiers == Identifiers::Joined {
            merge_runs(arena, final_nodes, parts, |arena, node| match node {
                CompactNode::Identifier(sid) if arena.str_val(sid).is_ascii() => {
                    Some((MergeKind::Identifier, sid))
                },
                _ => None,
            })
        } else {
            final_nodes
        }
    };

    // Phase 4: an empty-base script belongs to what follows it (`{}^{14}C`,
    // an MTEF script template with tvSU_PRECEDES, MathML `mprescripts`,
    // OMML `m:sPre`): make it a leading script of the next node. Scripts the
    // LaTeX parser left without a base after white space (`| '`) are
    // attached to the preceding atom by the parser itself. As in TeX, an
    // empty base is an atom of its own also after a big operator or a
    // function name: `\lim{}_x` sets x after an empty atom, not under lim,
    // and MathML `<mo>lim</mo><msub><mrow/><mi>x</mi></msub>` is drawn so.
    // Any script keeps its empty base (`x{}_1`), or leads the node after
    // it; the MTEF writer's `prescript_target` mirrors this.
    let mut coalesced: SmallVec<[NodeId; 8]> = SmallVec::new();
    for &id in merged_ids.iter().rev() {
        if empty_base_for_rules(arena, id, rules) {
            // A base of nothing would be none, and the scripts lead what
            // follows it.
            while coalesced.last().is_some_and(|&next| {
                can_take_prescripts(*arena.node(next))
                    && (rules.leading_only || !matches!(*arena.node(next), CompactNode::Row(_)))
                    && if rules.leading_only {
                        matches!(*arena.node(next), CompactNode::Row(span) if span.is_empty())
                    } else {
                        is_effectively_empty_node(arena, next)
                    }
            }) {
                coalesced.pop();
            }
        }
        if empty_base_for_rules(arena, id, rules)
            && let Some(&next_id) = coalesced.last()
            && !(rules.leading_only && {
                // As full normalization has them: the script, what it leads
                // and the two nodes after that.
                let mut around: SmallVec<[NodeId; 4]> = SmallVec::new();
                around.push(id);
                around.extend(coalesced.iter().rev().take(3).copied());
                joins_next(arena, &around, 1)
            })
            && let Some(prescripts) = leading_scripts_on(arena, id, next_id, rules)?
        {
            coalesced.pop();
            coalesced.push(prescripts);
            continue;
        }
        coalesced.push(id);
    }
    coalesced.reverse();

    Ok(coalesced)
}

/// The node that results from attaching the empty-base script `script` to
/// the following node `next`, or `None` when `next` cannot take leading
/// scripts.
///
/// A group is transparent to a leading script: a flattened group's scripts
/// lead its first node. A group that holds a direct line break may be kept
/// as a group instead: one in a table cell list (see
/// `normalize_span_keeping_breaks`), and one that also holds a style switch,
/// anywhere. The scripts lead the first node of such a kept group too, even
/// with a style switch (which refuses leading scripts on the group itself),
/// as the line break is checked first. So `{}^{a}{b\\c}` in a cell means
/// `{{}^{a}b}\\c` in one group; the writer spells it `{{{}^{a}b}\\ c}`. As
/// the base of a leading script the group would be written inside the
/// script's own group, where it is flattened on reading back.
fn leading_scripts_on(
    arena: &mut AstArena,
    script: NodeId,
    next: NodeId,
    rules: Rules,
) -> Step<Option<NodeId>> {
    if !empty_base_for_rules(arena, script, rules) {
        return Ok(None);
    }
    let Some((pre_sub, pre_sup)) = empty_base_scripts(arena, script) else {
        return Ok(None);
    };
    // A plain group is spliced by full normalization, so a script before it
    // leads its first node there; writing it so keeps the routes alike (and
    // MathML `msup` on nothing before `mrow` reads back so).
    if let CompactNode::Row(span) = *arena.node(next)
        && (has_direct_newline(arena, span)
            || rules.leading_only
                && !span.is_empty()
                && !is_idotsint_row(arena, span)
                && !has_direct_declaration(arena, span))
    {
        let mut children: SmallVec<[NodeId; 8]> = arena.children(span).into();
        let Some(&first) = children.first() else {
            return Ok(None);
        };
        if rules.leading_only && joins_next(arena, &children, 0) {
            return Ok(None);
        }
        let Some(led) = leading_scripts_on(arena, script, first, rules)? else {
            return Ok(None);
        };
        children[0] = led;
        let span = arena.push_children(&children)?;
        return Ok(Some(arena.push_node(CompactNode::Row(span))));
    }
    let takes = can_take_prescripts(*arena.node(next))
        && !matches!(*arena.node(next), CompactNode::Row(span) if has_direct_declaration(arena, span))
        // Not a script on nothing, nor one on what full normalization counts
        // as nothing (a zero-width space: `{}^b\mkern0mu^c`), so that the
        // writers' leading-only pass leads what full normalization leads.
        && !is_empty_base_script(arena, next)
        && !(rules.keeps_arguments && applies_to_next(arena, next));
    Ok(takes.then(|| {
        for part in [pre_sub, pre_sup].into_iter().filter(|part| part.is_some()) {
            arena.move_attrs(script, part);
        }
        arena.push_node(CompactNode::PreScripts {
            base: next,
            pre_sub,
            pre_sup,
        })
    }))
}

/// Whether full normalization joins node `at` of `list` with the node after
/// it before a script on nothing before it leads it: texts of one style,
/// numbers, and a text or number before a zero-width space it drops; never
/// the name or the argument of a function ([`parts_application`]), as rules
/// that keep arguments have it (the leading-only pass's among them). A writer
/// that leads the node alone would have the reader lead only part of the
/// joined run.
pub(crate) fn joins_next(arena: &AstArena, list: &[NodeId], at: usize) -> bool {
    let (Some(&node), Some(&after)) = (list.get(at), list.get(at + 1)) else {
        return false;
    };
    if parts_application(list.len(), at, |i| role_beside(arena, list[i])) {
        return false;
    }
    // As `merge_runs` joins them: alike attributes, and numbers of ASCII
    // digits with one decimal point at most (`½½` stays two numbers).
    let alike = arena.attrs(node) == arena.attrs(after);
    match (*arena.node(node), *arena.node(after)) {
        (CompactNode::Text(style, _), CompactNode::Text(other, _)) => alike && style == other,
        (CompactNode::Number(first), CompactNode::Number(second)) => {
            alike
                && number_decimal_points(arena.str_val(first))
                    .zip(number_decimal_points(arena.str_val(second)))
                    .is_some_and(|(first, second)| first + second <= 1)
        },
        (CompactNode::Text(..) | CompactNode::Number(_), CompactNode::Space(width)) => {
            width == Rational::zero()
        },
        _ => false,
    }
}

/// The node kinds whose adjacent runs normalization merges.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MergeKind {
    Text(TextStyle),
    Number,
    Identifier,
}

/// Return one covering span for a merged run when every contributing node has
/// an ordered source range. A missing or contradictory range makes the result
/// ambiguous, so the destination range is cleared instead of retaining the
/// first token's misleading partial span.
fn merged_source_range(arena: &AstArena, ids: &[NodeId]) -> Option<crate::error::Span> {
    let first = arena.source_range(*ids.first()?)?;
    let mut end = first.end;
    for &id in &ids[1..] {
        let span = arena.source_range(id)?;
        if span.start < end {
            return None;
        }
        end = span.end;
    }
    Some(crate::error::Span::new(first.start, end))
}

/// Merge each run of adjacent nodes that `key` gives the same kind into the
/// run's first node, interning the run's string once. With `parts`, a run
/// neither takes in nor goes on past the name or the argument of a function
/// ([`parts_application`]).
fn merge_runs(
    arena: &mut AstArena,
    ids: SmallVec<[NodeId; 8]>,
    parts: bool,
    key: impl Fn(&AstArena, CompactNode) -> Option<(MergeKind, StrId)>,
) -> SmallVec<[NodeId; 8]> {
    // Most lists are already normalized. Delay allocating a replacement list
    // until the first merge is found, then return the original SmallVec when
    // no run needs rewriting. This keeps the normal compact conversion path
    // allocation-free for already-separated atoms.
    let mut out: Option<SmallVec<[NodeId; 8]>> = None;
    let mut i = 0;
    while i < ids.len() {
        let first = ids[i];
        let Some((kind, first_sid)) = key(arena, *arena.node(first)) else {
            if let Some(out) = &mut out {
                out.push(first);
            }
            i += 1;
            continue;
        };
        let mut end = i + 1;
        let mut number_dots = (kind == MergeKind::Number)
            .then(|| number_decimal_points(arena.str_val(first_sid)))
            .flatten();
        while end < ids.len() {
            // Not into the name or the argument of a function.
            if parts && parts_application(ids.len(), end - 1, |j| role_beside(arena, ids[j])) {
                break;
            }
            let Some((next_kind, next_sid)) = key(arena, *arena.node(ids[end])) else {
                break;
            };
            if next_kind != kind || arena.attrs(ids[end]) != arena.attrs(first) {
                break;
            }
            if kind == MergeKind::Number {
                let Some(next_dots) = number_decimal_points(arena.str_val(next_sid)) else {
                    break;
                };
                let Some(previous_dots) = number_dots else {
                    break;
                };
                if previous_dots + next_dots > 1 {
                    break;
                }
                number_dots = Some(previous_dots + next_dots);
            }
            end += 1;
        }
        if end - i > 1 {
            let out = out.get_or_insert_with(|| {
                let mut prefix = SmallVec::new();
                prefix.extend_from_slice(&ids[..i]);
                prefix
            });
            let source_range = merged_source_range(arena, &ids[i..end]);
            let mut combined = String::from(arena.str_val(first_sid));
            for &id in &ids[i + 1..end] {
                if let Some((_, sid)) = key(arena, *arena.node(id)) {
                    combined.push_str(arena.str_val(sid));
                }
            }
            let sid = arena.push_str(&combined);
            *arena.node_mut_in_place(first) = match kind {
                MergeKind::Text(style) => CompactNode::Text(style, sid),
                MergeKind::Number => CompactNode::Number(sid),
                MergeKind::Identifier => CompactNode::Identifier(sid),
            };
            if let Some(span) = source_range {
                arena.set_source_range(first, span);
            } else {
                arena.clear_source_range(first);
            }
            out.push(first);
        } else if let Some(out) = &mut out {
            out.push(first);
        }
        i = end;
    }
    out.unwrap_or(ids)
}

/// A fraction whose delimiters TeX sizes by Rule 15e when it is alone between
/// them: barless (`\binom`), or ruled `\genfrac`.
fn is_fence_sized_fraction(arena: &AstArena, id: NodeId) -> bool {
    matches!(
        *arena.node(id),
        CompactNode::Fraction {
            kind: FractionKind::NoBar | FractionKind::Delimited,
            ..
        }
    )
}

/// Heap form of [`is_fence_sized_fraction`].
fn is_fence_sized_fraction_math(node: &MathNode) -> bool {
    matches!(
        node,
        MathNode::Fraction {
            kind: FractionKind::NoBar | FractionKind::Delimited,
            ..
        }
    )
}

/// The fraction in fences whose body is a group of that fraction alone
/// (`\left(a\atop b\right)`): the fences are not the fraction's own, as
/// they are when it is alone between them (`\binom`), and TeX sizes them as
/// any body's (Rule 19) and not as a fraction's (Rule 15e). The group stays.
fn fenced_group_fraction(arena: &AstArena, content: NodeSpan) -> Option<NodeId> {
    let [group] = *arena.children(content) else {
        return None;
    };
    let CompactNode::Row(inner) = *arena.node(group) else {
        return None;
    };
    match *arena.children(inner) {
        [fraction] if is_fence_sized_fraction(arena, fraction) => Some(fraction),
        _ => None,
    }
}

/// Normalize a single compact node. May replace it in-place via `arena.node_mut`.
fn normalize_compact_node_with_identifiers(
    arena: &mut AstArena,
    id: NodeId,
    depth: usize,
    rules: Rules,
) -> Step<()> {
    crate::error::request_checkpoint(1)?;
    if depth > super::MAX_AST_DEPTH {
        return Ok(());
    }
    if rules.leading_only {
        return normalize_compact_node_leading_only(arena, id, depth);
    }
    // A pre-script already carries an explicit base. Its contents may be a
    // token run whose grouping the writer intentionally preserves. The
    // leading-only pass must attach only implicit empty-base scripts around
    // it, never reinterpret that existing leading-script node.
    if rules.leading_only && matches!(*arena.node(id), CompactNode::PreScripts { .. }) {
        return Ok(());
    }
    let d = depth + 1;

    let node = *arena.node(id);
    match node {
        CompactNode::Row(span) => {
            normalize_row_node(arena, id, span, d, rules, false, true)?;
        },

        CompactNode::Styled(style, span) => {
            let new_span = normalize_compact_span_with_identifiers(arena, span, d, rules)?;
            // The font command's braces already scope a declaration, and the
            // parser reads `\mathtt{{\displaystyle x}}` without the inner
            // group. Drop a lone group here too: a style group
            // (`\tt\dbinom ab`), or one kept for its line break or `\middle`.
            let children = arena.children(new_span);
            let new_span = match children {
                [only] => match *arena.node(*only) {
                    CompactNode::Row(inner) => inner,
                    _ => new_span,
                },
                _ => new_span,
            };
            *arena.node_mut_in_place(id) = CompactNode::Styled(style, new_span);
        },

        CompactNode::Fenced {
            open,
            close,
            content,
        } => {
            if let Some(fraction) = fenced_group_fraction(arena, content) {
                // The group keeps the fences from being the fraction's own.
                normalize_compact_node_with_identifiers(arena, fraction, d + 1, rules)?;
                return Ok(());
            }
            // Normalize the fenced content as a row: flatten nested rows,
            // remove empty rows, merge adjacent text/number atoms, and attach
            // empty-base scripts to the preceding atom.  Middle delimiters are
            // leaves and pass through untouched.
            let new_content = normalize_compact_span_with_identifiers(arena, content, d, rules)?;
            // A group that is all of the body opens: nothing spaces after an
            // Open atom, and only punctuation before a Close one.
            let new_content = match *arena.children(new_content) {
                [only]
                    if matches!(*arena.node(only), CompactNode::Row(inner)
                    if !ends_in_punctuation(arena, inner)) =>
                {
                    open_lone_group(arena, new_content)
                },
                _ => new_content,
            };
            *arena.node_mut_in_place(id) = CompactNode::Fenced {
                open,
                close,
                content: new_content,
            };
        },

        CompactNode::Subscript { base, sub } => {
            normalize_compact_node_with_identifiers(arena, base, d, rules)?;
            open_prescripts_base(arena, base);
            normalize_compact_node_with_identifiers(arena, sub, d, rules.beside())?;
            flatten_empty_script(arena, id);
        },
        CompactNode::Superscript { base, sup } => {
            normalize_compact_node_with_identifiers(arena, base, d, rules)?;
            open_prescripts_base(arena, base);
            normalize_compact_node_with_identifiers(arena, sup, d, rules.beside())?;
            flatten_empty_script(arena, id);
        },
        CompactNode::SubSup { base, sub, sup } => {
            normalize_compact_node_with_identifiers(arena, base, d, rules)?;
            open_prescripts_base(arena, base);
            normalize_compact_node_with_identifiers(arena, sub, d, rules.beside())?;
            normalize_compact_node_with_identifiers(arena, sup, d, rules.beside())?;
            flatten_empty_script(arena, id);
        },
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            normalize_compact_node_with_identifiers(arena, base, d, rules)?;
            if pre_sub.is_some() {
                normalize_compact_node_with_identifiers(arena, pre_sub, d, rules.beside())?;
            }
            if pre_sup.is_some() {
                normalize_compact_node_with_identifiers(arena, pre_sup, d, rules.beside())?;
            }
            // Leading scripts stay leading scripts of their base. Without
            // scripts the node is its base; without a base it is an
            // empty-base script (one with nothing to precede).
            let sub = (pre_sub.is_some() && !is_effectively_empty_node(arena, pre_sub))
                .then_some(pre_sub);
            let sup = (pre_sup.is_some() && !is_effectively_empty_node(arena, pre_sup))
                .then_some(pre_sup);
            let replacement = match (sub, sup) {
                (None, None) => {
                    arena.replace_from(id, base);
                    return Ok(());
                },
                _ if !is_effectively_empty_node(arena, base) => CompactNode::PreScripts {
                    base,
                    pre_sub: sub.unwrap_or(NodeId::NONE),
                    pre_sup: sup.unwrap_or(NodeId::NONE),
                },
                // An effectively empty base (a zero-width space, an empty
                // row) is the empty row an empty-base script has.
                (Some(sub), Some(sup)) => CompactNode::SubSup {
                    base: arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
                    sub,
                    sup,
                },
                (Some(sub), None) => CompactNode::Subscript {
                    base: arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
                    sub,
                },
                (None, Some(sup)) => CompactNode::Superscript {
                    base: arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
                    sup,
                },
            };
            *arena.node_mut_in_place(id) = replacement;
        },

        // The base is an argument (`\overset{a}{{}_{1}\sum}`), whose braces
        // are no group.
        CompactNode::Overscript { base, over, .. } => {
            normalize_compact_node_with_identifiers(arena, base, d, rules)?;
            open_prescripts_base(arena, base);
            normalize_compact_node_with_identifiers(arena, over, d, rules.beside())?;
        },
        CompactNode::Underscript { base, under, .. } => {
            normalize_compact_node_with_identifiers(arena, base, d, rules)?;
            open_prescripts_base(arena, base);
            normalize_compact_node_with_identifiers(arena, under, d, rules.beside())?;
        },
        CompactNode::UnderOver {
            base, under, over, ..
        } => {
            normalize_compact_node_with_identifiers(arena, base, d, rules)?;
            open_prescripts_base(arena, base);
            normalize_compact_node_with_identifiers(arena, under, d, rules.beside())?;
            normalize_compact_node_with_identifiers(arena, over, d, rules.beside())?;
        },

        CompactNode::Fraction { num, den, .. } => {
            normalize_compact_node_with_identifiers(arena, num, d, rules.beside())?;
            normalize_compact_node_with_identifiers(arena, den, d, rules.beside())?;
        },
        CompactNode::Sqrt(inner) => {
            normalize_compact_node_with_identifiers(arena, inner, d, rules)?;
        },
        CompactNode::Root { index, radicand } => {
            normalize_compact_node_with_identifiers(arena, index, d, rules.beside())?;
            normalize_compact_node_with_identifiers(arena, radicand, d, rules)?;
        },

        CompactNode::Nary { sub, sup, body, .. } => {
            if sub.is_some() {
                normalize_compact_node_with_identifiers(arena, sub, d, rules.beside())?;
            }
            if sup.is_some() {
                normalize_compact_node_with_identifiers(arena, sup, d, rules.beside())?;
            }
            // A group body that becomes one operator with its body is an
            // ordinary atom of it (`\iint{\oint\relax a}`), as in a list.
            let grouped = !rules.leading_only && holds_operator_with_more(arena, body);
            let took_body = grouped && holds_operator_without_body(arena, body);
            normalize_compact_node_with_identifiers(arena, body, d, rules.beside())?;
            if grouped {
                operator_group(arena, body, took_body);
            }
        },

        CompactNode::Accent { base, .. } => {
            normalize_compact_node_with_identifiers(arena, base, d, rules)?;
        },

        CompactNode::Array { cells, .. } => {
            // Each cell is a Row node — normalize it, then keep internal line
            // breaks inside groups. A bare `\\`/`\cr` in a cell list is always
            // a row separator on re-parse, so a braced line break (`{a\\b}`),
            // a break within the cell, keeps its group, and a direct break is
            // put in one (`normalize_array_cell`).
            let cell_ids: SmallVec<[NodeId; 8]> = arena.children(cells).into();
            let mut new_cells: SmallVec<[NodeId; 8]> = SmallVec::new();
            for &cell_id in &cell_ids {
                if let CompactNode::Row(span) = *arena.node(cell_id) {
                    // The depth a nested `normalize_compact_node` call uses.
                    normalize_row_node(arena, cell_id, span, d + 1, rules.beside(), true, true)?;
                } else {
                    normalize_compact_node_with_identifiers(arena, cell_id, d, rules.beside())?;
                }
                let new_id = normalize_array_cell(arena, cell_id)?;
                new_cells.push(new_id);
            }
            let new_cells_span = arena.push_children(&new_cells)?;
            if let CompactNode::Array { cells: c, .. } = arena.node_mut_in_place(id) {
                *c = new_cells_span;
            }
        },
        CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
            // Preserve separate TeX identifier atoms within the whole cell
            // math list. Other normalization phases still run, including
            // nested row flattening, number/text merging and script
            // attachment.
            if let CompactNode::Row(span) = *arena.node(content) {
                let new_span = normalize_compact_span_with_identifiers(arena, span, d, rules)?;
                *arena.node_mut_in_place(content) = CompactNode::Row(new_span);
            } else {
                normalize_compact_node_with_identifiers(arena, content, d, rules)?;
            }
        },

        CompactNode::Phantom(inner, _)
        | CompactNode::Boxed { content: inner, .. }
        | CompactNode::Actuarial { content: inner, .. } => {
            normalize_compact_node_with_identifiers(arena, inner, d, rules)?;
        },
        CompactNode::Reflect { content: inner, .. } => {
            normalize_compact_node_with_identifiers(arena, inner, d, rules)?;
        },
        CompactNode::Cancel { content, .. } | CompactNode::RaiseBox { content, .. } => {
            normalize_compact_node_with_identifiers(arena, content, d, rules)?;
        },
        CompactNode::Scaled { content, .. } => {
            normalize_compact_node_with_identifiers(arena, content, d, rules)?;
            // Sizing commands only apply to delimiter symbols. If the parser
            // produced a wrapper around anything else, the writer will drop the
            // sizing command and just emit the content. Flatten the wrapper now
            // so that the emitted bracing matches the re-parsed shape.
            match *arena.node(content) {
                CompactNode::Symbol(
                    SymbolKind::Open | SymbolKind::Close | SymbolKind::Fence,
                    _,
                ) => {
                    // Keep the sizing wrapper for delimiters.
                },
                CompactNode::Row(span) => {
                    let children: SmallVec<[NodeId; 8]> = arena.children(span).into();
                    let new_span = arena.push_children(&children)?;
                    *arena.node_mut_in_place(id) = CompactNode::Row(new_span);
                    arena.settle_attrs(id);
                },
                _ => {
                    arena.replace_from(id, content);
                },
            }
        },
        CompactNode::Color { color, content } => {
            normalize_compact_node_with_identifiers(arena, content, d, rules)?;
            // TeX sets a color as a group: leading scripts on an atom of
            // another class in one are its group, an ordinary atom, as the
            // reader reads them in the argument (`\textcolor{d}{{}_{2}\lneq}`)
            // and as `\sideset` in a color writes them.
            if is_classed_prescripts(arena, content) {
                let span = arena.push_children(&[content])?;
                let content = arena.push_node(CompactNode::Row(span));
                *arena.node_mut_in_place(id) = CompactNode::Color { color, content };
            }
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            normalize_compact_node_with_identifiers(arena, display, d, rules)?;
            normalize_compact_node_with_identifiers(arena, text, d, rules)?;
            normalize_compact_node_with_identifiers(arena, script, d, rules)?;
            normalize_compact_node_with_identifiers(arena, script_script, d, rules)?;
        },
        CompactNode::MathAtom { atom_type, content } => {
            normalize_compact_node_with_identifiers(arena, content, d, rules)?;
            if atom_type == MathAtomType::Ord && !rules.leading_only {
                ordinary_operator_body(arena, content);
            }
            settle_class_atom(arena, id)?;
        },
        CompactNode::StructuredOperator { content, .. } => {
            normalize_compact_node_with_identifiers(arena, content, d, rules.in_name())?;
        },
        // The command itself is kept as written; its argument groups are
        // normalized as groups, never merged into each other or the row.
        CompactNode::UndefinedCommand { arguments, .. } => {
            let groups: SmallVec<[NodeId; 4]> = arena.children(arguments).into();
            for group in groups {
                if let CompactNode::Row(span) = *arena.node(group) {
                    let span = normalize_compact_span_with_identifiers(arena, span, d, rules)?;
                    *arena.node_mut_in_place(group) = CompactNode::Row(span);
                }
            }
        },

        // Leaf nodes: nothing to normalize
        CompactNode::Number(_)
        | CompactNode::Identifier(_)
        | CompactNode::Operator { .. }
        | CompactNode::Symbol(_, _)
        | CompactNode::Text(_, _)
        | CompactNode::Space(_)
        | CompactNode::Newline
        | CompactNode::Middle(_)
        | CompactNode::ColAlign(_)
        | CompactNode::Rule { .. }
        | CompactNode::StyleSwitch(_)
        | CompactNode::SizeScale(_) => {},
    }
    Ok(())
}

/// Recurse through a compact node while changing only empty-base scripts in
/// the child sequences. The ordinary normalizer also flattens rows, merges
/// runs and settles table-cell wrappers, which are deliberately outside this
/// parse-once semantic pass.
fn normalize_compact_node_leading_only(arena: &mut AstArena, id: NodeId, depth: usize) -> Step<()> {
    if depth > super::MAX_AST_DEPTH {
        return Ok(());
    }
    let child = |arena: &mut AstArena, child: NodeId, depth: usize| {
        if child.is_some() {
            normalize_compact_node_with_identifiers(
                arena,
                child,
                depth,
                Rules {
                    leading_only: true,
                    ..Rules::DEFAULT
                },
            )
        } else {
            Ok(())
        }
    };
    match *arena.node(id) {
        CompactNode::PreScripts { .. } => {},
        CompactNode::Row(span) | CompactNode::Styled(_, span) => {
            let span = normalize_compact_span_with_identifiers(
                arena,
                span,
                depth + 1,
                Rules {
                    leading_only: true,
                    ..Rules::DEFAULT
                },
            )?;
            match arena.node_mut_in_place(id) {
                CompactNode::Row(slot) | CompactNode::Styled(_, slot) => *slot = span,
                _ => unreachable!(),
            }
            if matches!(*arena.node(id), CompactNode::Row(_))
                && let [only] = arena.children(span)
                && matches!(*arena.node(*only), CompactNode::PreScripts { .. })
                && !is_classed_prescripts(arena, *only)
            {
                arena.replace_from(id, *only);
            }
        },
        CompactNode::Fenced { content, .. } => {
            let span = normalize_compact_span_with_identifiers(
                arena,
                content,
                depth + 1,
                Rules {
                    leading_only: true,
                    ..Rules::DEFAULT
                },
            )?;
            if let CompactNode::Fenced { content, .. } = arena.node_mut_in_place(id) {
                *content = span;
            }
        },
        CompactNode::Subscript { base, sub }
        | CompactNode::Superscript { base, sup: sub }
        | CompactNode::SubSup { base, sub, .. } => {
            child(arena, base, depth + 1)?;
            child(arena, sub, depth + 1)?;
            if let CompactNode::SubSup { sup, .. } = *arena.node(id) {
                child(arena, sup, depth + 1)?;
            }
        },
        CompactNode::Overscript { base, over, .. }
        | CompactNode::Underscript {
            base, under: over, ..
        } => {
            child(arena, base, depth + 1)?;
            child(arena, over, depth + 1)?;
        },
        CompactNode::UnderOver {
            base, under, over, ..
        } => {
            child(arena, base, depth + 1)?;
            child(arena, under, depth + 1)?;
            child(arena, over, depth + 1)?;
        },
        CompactNode::Fraction { num, den, .. } => {
            child(arena, num, depth + 1)?;
            child(arena, den, depth + 1)?;
        },
        CompactNode::Sqrt(inner) => child(arena, inner, depth + 1)?,
        CompactNode::Root { index, radicand } => {
            child(arena, index, depth + 1)?;
            child(arena, radicand, depth + 1)?;
        },
        CompactNode::Nary { sub, sup, body, .. } => {
            child(arena, sub, depth + 1)?;
            child(arena, sup, depth + 1)?;
            child(arena, body, depth + 1)?;
        },
        CompactNode::Accent { base, .. } => child(arena, base, depth + 1)?,
        CompactNode::Array { cells, .. } => {
            let ids: SmallVec<[NodeId; 8]> = arena.children(cells).into();
            for cell in ids {
                child(arena, cell, depth + 1)?;
            }
        },
        CompactNode::AlignedCell { content, .. }
        | CompactNode::SpannedCell { content, .. }
        | CompactNode::Phantom(content, _)
        | CompactNode::Reflect { content, .. }
        | CompactNode::Boxed { content, .. }
        | CompactNode::Actuarial { content, .. }
        | CompactNode::Cancel { content, .. }
        | CompactNode::Scaled { content, .. }
        | CompactNode::RaiseBox { content, .. }
        | CompactNode::Color { content, .. }
        | CompactNode::MathAtom { content, .. }
        | CompactNode::StructuredOperator { content, .. } => {
            child(arena, content, depth + 1)?;
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            child(arena, display, depth + 1)?;
            child(arena, text, depth + 1)?;
            child(arena, script, depth + 1)?;
            child(arena, script_script, depth + 1)?;
        },
        CompactNode::UndefinedCommand { arguments, .. } => {
            let ids: SmallVec<[NodeId; 4]> = arena.children(arguments).into();
            for argument in ids {
                child(arena, argument, depth + 1)?;
            }
        },
        CompactNode::Number(_)
        | CompactNode::Identifier(_)
        | CompactNode::Operator { .. }
        | CompactNode::Symbol(_, _)
        | CompactNode::Text(_, _)
        | CompactNode::Space(_)
        | CompactNode::Newline
        | CompactNode::Middle(_)
        | CompactNode::ColAlign(_)
        | CompactNode::Rule { .. }
        | CompactNode::StyleSwitch(_)
        | CompactNode::SizeScale(_) => {},
    }
    Ok(())
}

/// Whether `base` is a large operator (`\sum`, `\lim`, `\mathop{…}`,
/// `\operatorname*{…}`), whose scripts are its limits. A present limit is
/// set even when it is empty, as TeX sets it (`\lim_{}x` has an empty limit
/// below it in display style, 7pt deeper than `\lim x`), so its script
/// node is kept. A horizontal brace is one too (`\underbrace` is a
/// `\mathop`). A coloured operator (`{\color{red}\sum}_{}`) is a group,
/// an ordinary atom in TeX, whose scripts are no limits.
pub(crate) fn is_limit_base(arena: &AstArena, mut base: NodeId) -> bool {
    while let CompactNode::Row(span) = *arena.node(base)
        && let &[only] = arena.children(span)
    {
        base = only;
    }
    is_limit_operator(arena.node(base))
        || crate::ast::brace_side(arena, base).is_some()
        || matches!(*arena.node(base), CompactNode::Row(span) if is_idotsint_row(arena, span))
}

/// Drop the line breaks and style switches from every limit that draws
/// nothing (only empty groups, zero-width glue, invisible operators and
/// such controls; see [`crate::latex::blank_limit`]), as the LaTeX reader
/// does when it reads a limit: `<munder><mo>∑</mo><mrow><mspace
/// linebreak="newline"/></mrow></munder>` is `\sum_{}`. The invisible
/// operators stay. A limit with anything visible in it, and a line break
/// anywhere else, is left alone. A limit is a script of a limit base
/// ([`is_limit_base`]), a stack label over or under one, or a script of an
/// n-ary operator. Every reader's tree goes through here, before it is set
/// and before it is written.
pub(crate) fn settle_blank_limits(arena: &mut AstArena, roots: NodeSpan) {
    // Most trees have no line break or style switch at all.
    if !arena
        .nodes()
        .iter()
        .any(|node| matches!(node, CompactNode::Newline | CompactNode::StyleSwitch(_)))
    {
        return;
    }
    let Some(roots) = arena.try_children(roots) else {
        return;
    };
    let mut seen = vec![false; arena.node_count()];
    let mut pending: Vec<NodeId> = roots.to_vec();
    let mut limits: Vec<NodeId> = Vec::new();
    while let Some(id) = pending.pop() {
        let Some(node) = arena.try_node(id) else {
            continue;
        };
        if std::mem::replace(&mut seen[id.index()], true) {
            continue;
        }
        let node = *node;
        match node {
            CompactNode::Subscript { base, sub: a }
            | CompactNode::Superscript { base, sup: a }
            | CompactNode::Underscript { base, under: a, .. }
            | CompactNode::Overscript { base, over: a, .. }
                if is_limit_base(arena, base) =>
            {
                limits.push(a);
            },
            CompactNode::SubSup { base, sub, sup }
            | CompactNode::UnderOver {
                base,
                under: sub,
                over: sup,
                ..
            } if is_limit_base(arena, base) => limits.extend([sub, sup]),
            CompactNode::Nary { sub, sup, .. } => limits.extend([sub, sup]),
            _ => {},
        }
        pending.extend(super::compact_children(arena, &node));
    }
    for limit in limits {
        if limit.is_some() && crate::latex::blank_limit(arena, limit).is_some() {
            crate::latex::drop_blank_controls(arena, limit);
        }
    }
}

/// [`is_limit_base`] for the high-level AST.
fn is_limit_base_math(mut base: &MathNode) -> bool {
    while let MathNode::Row(nodes) = base
        && let [only] = nodes.as_slice()
    {
        base = only;
    }
    is_limit_operator_math(base)
        || crate::ast::brace_side_math(base).is_some()
        || matches!(base, MathNode::Row(nodes) if is_idotsint_math(nodes))
}

/// If a script node's subscript and/or superscript argument is effectively
/// empty, collapse it to its base (or to the remaining non-empty script kind).
/// An empty script marker carries no visual or semantic information, but
/// preserving the wrapper makes the writer emit extra braces that disappear on
/// re-parse.
fn flatten_empty_script(arena: &mut AstArena, id: NodeId) {
    let node = *arena.node(id);
    if let CompactNode::Subscript { base, .. }
    | CompactNode::Superscript { base, .. }
    | CompactNode::SubSup { base, .. } = node
        && is_limit_base(arena, base)
    {
        return;
    }
    let base = match node {
        CompactNode::Subscript { base, sub } if is_effectively_empty_node(arena, sub) => base,
        CompactNode::Superscript { base, sup } if is_effectively_empty_node(arena, sup) => base,
        CompactNode::SubSup { base, sub, sup } => {
            let sub_empty = is_effectively_empty_node(arena, sub);
            let sup_empty = is_effectively_empty_node(arena, sup);
            if sub_empty && sup_empty {
                base
            } else if sub_empty {
                let new_id = arena.push_node(CompactNode::Superscript { base, sup });
                arena.replace_from(id, new_id);
                return;
            } else if sup_empty {
                let new_id = arena.push_node(CompactNode::Subscript { base, sub });
                arena.replace_from(id, new_id);
                return;
            } else {
                return;
            }
        },
        _ => return,
    };
    arena.replace_from(id, base);
}

/// True if `id` refers to a node that produces no output when written.
/// Currently covers empty Rows and sizing wrappers (\big, \Big, ...) whose
/// content is itself empty — both render as nothing in the output stream.
pub(crate) fn is_effectively_empty_node(arena: &AstArena, id: NodeId) -> bool {
    if !id.is_some() {
        return true;
    }
    match *arena.node(id) {
        CompactNode::Row(span) => arena
            .children(span)
            .iter()
            .all(|&child| is_effectively_empty_node(arena, child)),
        CompactNode::Scaled { content, .. } => is_effectively_empty_node(arena, content),
        CompactNode::Space(r) => r == Rational::zero(),
        CompactNode::Styled(_, span) => arena
            .children(span)
            .iter()
            .all(|&child| is_effectively_empty_node(arena, child)),
        // A color wrapper with no visible content is transparent to every
        // writer. Recognize it here so an empty colored prescript is removed
        // before a following empty-base script is classified.
        CompactNode::Color { content, .. } => is_effectively_empty_node(arena, content),
        _ => false,
    }
}

/// True for a Row span that is the canonical `\idotsint` expansion
/// `\int \cdots \int`.
fn is_idotsint_row(arena: &AstArena, span: NodeSpan) -> bool {
    is_idotsint_ids(arena, arena.children(span))
}

/// Whether `children` are the three symbols `∫⋯∫` of `\idotsint`.
pub(crate) fn is_idotsint_ids(arena: &AstArena, children: &[NodeId]) -> bool {
    if children.len() != 3 {
        return false;
    }
    let is_int = |id: NodeId| {
        matches!(
            *arena.node(id),
            CompactNode::Symbol(SymbolKind::LargeOp, sid)
                if arena.str_val(sid) == "\u{222B}"
        )
    };
    let is_dots = |id: NodeId| {
        matches!(
            *arena.node(id),
            CompactNode::Symbol(SymbolKind::Ordinary, sid)
                if arena.str_val(sid) == "\u{22EF}"
        )
    };
    is_int(children[0]) && is_dots(children[1]) && is_int(children[2])
}

fn has_direct_declaration(arena: &AstArena, span: NodeSpan) -> bool {
    arena
        .children(span)
        .iter()
        .any(|&id| is_declaration(*arena.node(id)))
}

/// A style or size switch, whose group must not be opened: it would apply to
/// the siblings after the group.
fn is_declaration(node: CompactNode) -> bool {
    matches!(
        node,
        CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_)
    )
}

/// Heap counterpart of [`is_declaration`].
fn is_declaration_math(node: &MathNode) -> bool {
    matches!(node, MathNode::StyleSwitch(_) | MathNode::SizeSwitch(_))
}

/// Normalize a `Row` node in place: normalize its list, then (with `unwrap`)
/// unwrap a single child. With `keep_break_groups` (see
/// `normalize_span_keeping_breaks`), a lone group holding a line break stays a
/// group.
fn normalize_row_node(
    arena: &mut AstArena,
    id: NodeId,
    span: NodeSpan,
    depth: usize,
    rules: Rules,
    keep_break_groups: bool,
    unwrap: bool,
) -> Step<()> {
    let new_span = normalize_span_keeping_breaks(arena, span, depth, rules, keep_break_groups)?;
    let new_span = if rules.leading_only {
        new_span
    } else {
        open_lone_group(arena, new_span)
    };
    let children = arena.children(new_span);
    if unwrap
        && let [only] = children
        && !keeps_its_group(arena, *only, keep_break_groups)
    {
        // Unwrap single-child Row: replace this node with its child
        arena.replace_from(id, *only);
    } else {
        *arena.node_mut_in_place(id) = CompactNode::Row(new_span);
    }
    Ok(())
}

/// The list of the group that is all of `span`, where nothing is beside the
/// group's edges (the whole formula, or a group's own list): TeX sets its
/// atoms alike either way. Otherwise `span`. (Not in a fence's body, whose
/// list starts and ends with the fences, nor a LaTeX group ending with dots,
/// which amsmath sets by what follows them: `{{}\cdots}` is narrower than
/// `{}\cdots`. A list another format reads is no such group.)
fn open_lone_group(arena: &AstArena, span: NodeSpan) -> NodeSpan {
    match *arena.children(span) {
        [only] => match *arena.node(only) {
            CompactNode::Row(inner)
                if !inner.is_empty()
                    && arena.attrs(only).is_none()
                    && !is_idotsint_row(arena, inner)
                    && !has_direct_declaration(arena, inner)
                    && !has_direct_middle(arena, inner)
                    && !has_direct_newline(arena, inner)
                    && !(arena.is_dotted_group(only) && ends_with_dots(arena, inner)) =>
            {
                inner
            },
            _ => span,
        },
        _ => span,
    }
}

/// Whether the list ends with an ellipsis amsmath's `\cdots`/`\ldots` sets
/// by the token after it.
fn ends_with_dots(arena: &AstArena, span: NodeSpan) -> bool {
    arena.children(span).last().is_some_and(|&last| {
        matches!(*arena.node(last), CompactNode::Symbol(_, sid)
            if matches!(arena.str_val(sid), "\u{22EF}" | "\u{2026}"))
    })
}

/// A script base that is a group of leading scripts alone is those scripts:
/// the writer groups a base anyway (`{{}_{1}\sum}^{2}`).
fn open_prescripts_base(arena: &mut AstArena, base: NodeId) {
    if let CompactNode::Row(span) = *arena.node(base)
        && let [only] = *arena.children(span)
        && is_classed_prescripts(arena, only)
    {
        arena.replace_from(base, only);
    }
}

/// Whether a group of `children` (a `Row` other formats write in line) is
/// told apart from its list only by its braces: leading scripts on an atom
/// of another class at an edge, which the LaTeX writer writes bare
/// (`a{{}^{2}+}b` is not `a{}^{2}+b`).
pub(crate) fn group_edges_keep_class(arena: &AstArena, children: &[NodeId]) -> bool {
    let classed = |id: &NodeId| {
        matches!(*arena.node(*id), CompactNode::PreScripts { .. }) && !is_ordinary(arena, *id, 0)
    };
    children.first().is_some_and(classed) || children.last().is_some_and(classed)
}

/// Whether `id` is a leading script on an atom of another class than
/// ordinary, which the LaTeX writer writes without a group (`{}_{b}+`): a group
/// of it alone is an ordinary atom of its own, `{{}_{b}+}`.
pub(crate) fn is_classed_prescripts(arena: &AstArena, id: NodeId) -> bool {
    matches!(*arena.node(id), CompactNode::PreScripts { base, .. }
        if crate::ast::atoms::braces_make_ordinary(arena, base))
}

/// Give the class atom at `id` the form the reader gives its spelling,
/// once what it holds is settled (normalized, or colors the LaTeX writer
/// does not write dropped from it):
/// - A class atom of operator glyphs is one symbol of its class, as the
///   reader reads `\mathrel{\approx\approx}`; so is one that is such a run
///   only without an empty color (`\mathord{=\in\color{}}`).
/// - Leading scripts on an atom of another class are their group in it, as
///   the reader reads `\mathord{{}_{2}\lneq}` and as TeX sets a color
///   (see the `Color` arm); `\sideset` in a class atom gives them bare.
pub(crate) fn settle_class_atom(arena: &mut AstArena, id: NodeId) -> crate::error::Result<()> {
    let CompactNode::MathAtom { atom_type, content } = *arena.node(id) else {
        return Ok(());
    };
    if let Some((kind, text)) = crate::latex::parse::glyph_run_text(arena, atom_type, content) {
        let sid = arena.push_str(&text);
        *arena.node_mut_in_place(id) = CompactNode::Symbol(kind, sid);
    } else if is_classed_prescripts(arena, content) {
        let span = arena.push_children(&[content])?;
        let content = arena.push_node(CompactNode::Row(span));
        *arena.node_mut_in_place(id) = CompactNode::MathAtom { atom_type, content };
    }
    Ok(())
}

/// Whether the one node of a group keeps the group around it: a declaration
/// would apply to what follows the group, a break group in a cell list
/// would be a row separator, and leading scripts on an atom of another class
/// are an ordinary atom only in their group.
fn keeps_its_group(arena: &AstArena, only: NodeId, keep_break_groups: bool) -> bool {
    match *arena.node(only) {
        CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_) => true,
        CompactNode::PreScripts { .. } => is_classed_prescripts(arena, only),
        CompactNode::Row(inner) => keep_break_groups && has_direct_newline(arena, inner),
        _ => false,
    }
}

fn has_direct_middle(arena: &AstArena, span: NodeSpan) -> bool {
    arena
        .children(span)
        .iter()
        .any(|&id| matches!(*arena.node(id), CompactNode::Middle(_)))
}

/// Whether TeX may space the end of `span` before a Close atom otherwise than
/// at the end of a group: it ends in punctuation, or in what is not an atom.
fn ends_in_punctuation(arena: &AstArena, span: NodeSpan) -> bool {
    use crate::ast::atoms::{AtomType, classify_node_c_in, is_invisible};
    use crate::ast::style::MathStyle;
    let mut span = span;
    for _ in 0..8 {
        let Some(&last) = arena.children(span).last() else {
            return true;
        };
        match *arena.node(last) {
            CompactNode::Styled(_, inner) => span = inner,
            CompactNode::Space(_)
            | CompactNode::StyleSwitch(_)
            | CompactNode::SizeScale(_)
            | CompactNode::MathChoice { .. }
            | CompactNode::Newline
            | CompactNode::Middle(_) => return true,
            // A color is one ordinary atom (see `is_ordinary`).
            CompactNode::Color { .. } => return false,
            // Written `{}`, an empty ordinary atom.
            CompactNode::Symbol(_, text) if is_invisible(arena.str_val(text)) => return false,
            _ => return classify_node_c_in(arena, last, MathStyle::Text) == AtomType::Punct,
        }
    }
    true
}

fn has_direct_newline(arena: &AstArena, span: NodeSpan) -> bool {
    arena
        .children(span)
        .iter()
        .any(|&id| matches!(*arena.node(id), CompactNode::Newline))
}

/// Source whitespace is consumed by the parser. Keep authored math spaces,
/// including edge kerns. A line break stored as direct cell content would be
/// a row separator when written, so it becomes a braced break (`{\\}`, which
/// the parser reads back as such a direct break) within the cell.
fn normalize_array_cell(arena: &mut AstArena, cell_id: NodeId) -> Step<NodeId> {
    if matches!(arena.node(cell_id), CompactNode::Newline) {
        // A cell that is only a break, unwrapped from its one-child list.
        let group = arena.push_children(&[cell_id])?;
        let group = arena.push_node(CompactNode::Row(group));
        let cell = arena.push_children(&[group])?;
        return Ok(arena.push_node(CompactNode::Row(cell)));
    }
    let CompactNode::Row(span) = *arena.node(cell_id) else {
        return Ok(cell_id);
    };
    let children = arena.children(span);
    let Some(first_break) = children
        .iter()
        .position(|&id| matches!(arena.node(id), CompactNode::Newline))
    else {
        return Ok(cell_id);
    };
    let mut children: SmallVec<[NodeId; 8]> = children.into();
    for id in &mut children[first_break..] {
        if matches!(arena.node(*id), CompactNode::Newline) {
            let span = arena.push_children(&[*id])?;
            *id = arena.push_node(CompactNode::Row(span));
        }
    }
    let span = arena.push_children(&children)?;
    Ok(arena.push_node(CompactNode::Row(span)))
}

/// True if `id` is a script node whose base is effectively empty.  Such nodes
/// arise when a sub/superscript marker is not attached to an explicit base
/// during parsing (e.g. `sm\Big'` where `\Big` has no content).
pub(crate) fn is_empty_base_script(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => is_empty_script_base(arena, base),
        _ => false,
    }
}

/// The leading-only writer pass recognizes the explicit empty group form. A
/// colored or sized empty base may deliberately keep an adjacent script apart
/// after its wrapper is dropped by a target writer.
fn empty_base_for_rules(arena: &AstArena, id: NodeId, rules: Rules) -> bool {
    if !rules.leading_only {
        return is_empty_base_script(arena, id);
    }
    let base = match *arena.node(id) {
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => base,
        _ => return false,
    };
    matches!(*arena.node(base), CompactNode::Row(span) if span.is_empty())
}

/// True for an implicit empty script base. An expressible color remains
/// an explicit atom even when its body is empty.
fn is_empty_script_base(arena: &AstArena, id: NodeId) -> bool {
    if !id.is_some() {
        return true;
    }
    match *arena.node(id) {
        CompactNode::Row(span) => arena
            .children(span)
            .iter()
            .all(|&child| is_empty_script_base(arena, child)),
        CompactNode::Scaled { content, .. } => is_empty_script_base(arena, content),
        // An empty `<mi/>` base writes nothing and reads back as `{}`.
        CompactNode::Identifier(sid) => arena.str_val(sid).is_empty(),
        CompactNode::Space(r) => r == Rational::zero(),
        _ => false,
    }
}

/// True for a node that can serve as the base of a sub/superscript.
///
/// Script-marker nodes and spacing helpers are excluded because they cannot
/// serve as a stable base. Fence separators are allowed here because a
/// following empty-base script is a script on that separator in the current
/// row, and retaining the helper node would make writer passes disagree.
pub(crate) fn can_carry_script(node: CompactNode) -> bool {
    !matches!(
        node,
        CompactNode::Subscript { .. }
            | CompactNode::Superscript { .. }
            | CompactNode::SubSup { .. }
            | CompactNode::PreScripts { .. }
            | CompactNode::ColAlign(_)
            | CompactNode::StyleSwitch(_)
            | CompactNode::SizeScale(_)
            | CompactNode::Newline
            | CompactNode::Space(_)
    )
}

/// Build a new script node whose base is `base` and whose sub/superscripts are
/// taken from the empty-base script node `script_id`.
/// The scripts (`NodeId::NONE` when absent) of a script node whose base is
/// empty.
fn empty_base_scripts(arena: &AstArena, id: NodeId) -> Option<(NodeId, NodeId)> {
    if !is_empty_base_script(arena, id) {
        return None;
    }
    match *arena.node(id) {
        CompactNode::Subscript { sub, .. } => Some((sub, NodeId::NONE)),
        CompactNode::Superscript { sup, .. } => Some((NodeId::NONE, sup)),
        CompactNode::SubSup { sub, sup, .. } => Some((sub, sup)),
        _ => None,
    }
}

/// Whether a node takes a script directly after it as its limit or script:
/// a big operator (`\int_C`) or a function name (`\lim_x`, `\sin^2`). A
/// script on an empty group after one is the group's (`\lim{}_x`).
pub(crate) fn takes_limits(arena: &AstArena, node: CompactNode) -> bool {
    match node {
        CompactNode::Symbol(SymbolKind::LargeOp, _) => true,
        CompactNode::Operator { .. } | CompactNode::StructuredOperator { .. } => true,
        // MathML writes function names as `<mi>lim</mi>` or `<mo>sin</mo>`.
        CompactNode::Identifier(name) | CompactNode::Symbol(_, name) => {
            is_function_name(arena.str_val(name))
        },
        CompactNode::MathAtom {
            atom_type: MathAtomType::Op,
            ..
        } => true,
        _ => false,
    }
}

/// Whether a node can be the base of leading scripts.
///
/// A closing delimiter ends what is before it: a script on nothing before
/// one (MathML `<msup><mrow/>…</msup><mo>)</mo>`, as KaTeX writes `{}^n)`)
/// stays one. Leading scripts written as such (`mmultiscripts`) are kept.
pub(crate) fn can_take_prescripts(node: CompactNode) -> bool {
    !matches!(
        node,
        CompactNode::PreScripts { .. }
            | CompactNode::Symbol(SymbolKind::Close, _)
            | CompactNode::Middle(_)
            | CompactNode::ColAlign(_)
            | CompactNode::StyleSwitch(_)
            | CompactNode::SizeScale(_)
            | CompactNode::Newline
            | CompactNode::Space(_)
    )
}

pub(crate) fn make_script_with_base(
    arena: &mut AstArena,
    base: NodeId,
    script_id: NodeId,
) -> NodeId {
    // The base keeps its own size: the script's is its scripts'.
    if let Some((sub, sup)) = empty_base_scripts(arena, script_id) {
        for part in [sub, sup].into_iter().filter(|part| part.is_some()) {
            arena.move_attrs(script_id, part);
        }
    }
    match *arena.node(script_id) {
        CompactNode::Subscript { sub, .. } => arena.push_node(CompactNode::Subscript { base, sub }),
        CompactNode::Superscript { sup, .. } => {
            arena.push_node(CompactNode::Superscript { base, sup })
        },
        CompactNode::SubSup { sub, sup, .. } => {
            arena.push_node(CompactNode::SubSup { base, sub, sup })
        },
        _ => script_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::compact::CompactExpr;
    use crate::error::Config;
    use crate::reader::Reader;
    use crate::reader::mathml::MathmlReader;

    /// On either way of normalizing.
    #[test]
    fn what_goes_takes_its_attributes_along() {
        let zero = MathNode::Attributed {
            attrs: NodeAttrs::with_size(FontSize::Points(Rational::new(20, 1))),
            content: Box::new(MathNode::Space(Rational::zero())),
        };
        let expr = MathExpr::block(vec![MathNode::Identifier("x".into()), zero]);
        for normalize in [
            normalize_compact_expr,
            normalize_compact_expr_keeping_identifiers,
        ] {
            let mut expr = CompactExpr::from_math_expr(&expr).unwrap();
            assert!(expr.arena.has_attrs());
            normalize(&mut expr).unwrap();
            assert!(!expr.arena.has_attrs());
        }
    }

    #[test]
    fn normalization_copies_explicit_space_basis_with_the_node() {
        let space = MathNode::ExplicitSpace {
            width: super::super::Rational::new(1, 2),
            basis: super::super::SpaceBasis::MathMu,
        };
        for n in [
            MathNode::Row(vec![space.clone()]),
            MathNode::Superscript {
                base: Box::new(space.clone()),
                sup: Box::new(MathNode::Row(Vec::new())),
            },
            MathNode::PreScripts {
                base: Box::new(space.clone()),
                pre_sub: None,
                pre_sup: None,
            },
        ] {
            let mut compact = CompactExpr::from_math_expr(&MathExpr::inline(vec![n])).unwrap();
            normalize_compact_expr(&mut compact).unwrap();
            assert_eq!(compact.to_math_expr().unwrap().nodes, vec![space.clone()]);
        }
    }

    #[test]
    fn flatten_nested_rows() {
        // Use Symbols rather than Identifiers here so the test isolates Row
        // flattening from the Identifier-merging phase.
        let mut expr = MathExpr::inline(vec![
            MathNode::Symbol(SymbolKind::Ordinary, "a".into()),
            MathNode::Row(vec![
                MathNode::Symbol(SymbolKind::Ordinary, "b".into()),
                MathNode::Symbol(SymbolKind::Ordinary, "c".into()),
            ]),
            MathNode::Symbol(SymbolKind::Ordinary, "d".into()),
        ]);
        normalize_expr(&mut expr).unwrap();
        assert_eq!(expr.nodes.len(), 4);
        assert_eq!(
            expr.nodes[1],
            MathNode::Symbol(SymbolKind::Ordinary, "b".into())
        );
        assert_eq!(
            expr.nodes[2],
            MathNode::Symbol(SymbolKind::Ordinary, "c".into())
        );
    }

    #[test]
    fn unwrap_single_child_row() {
        let mut expr = MathExpr::inline(vec![MathNode::Row(vec![MathNode::Number("42".into())])]);
        normalize_expr(&mut expr).unwrap();
        assert_eq!(expr.nodes.len(), 1);
        assert_eq!(expr.nodes[0], MathNode::Number("42".into()));
    }

    #[test]
    fn remove_empty_rows() {
        // Use Symbols rather than Identifiers here so the test isolates empty
        // Row removal from the Identifier-merging phase.
        let mut expr = MathExpr::inline(vec![
            MathNode::Symbol(SymbolKind::Ordinary, "x".into()),
            MathNode::Row(vec![]),
            MathNode::Symbol(SymbolKind::Ordinary, "y".into()),
        ]);
        normalize_expr(&mut expr).unwrap();
        assert_eq!(expr.nodes.len(), 2);
        assert_eq!(
            expr.nodes[0],
            MathNode::Symbol(SymbolKind::Ordinary, "x".into())
        );
        assert_eq!(
            expr.nodes[1],
            MathNode::Symbol(SymbolKind::Ordinary, "y".into())
        );
    }

    #[test]
    fn merge_adjacent_text() {
        let mut expr = MathExpr::inline(vec![
            MathNode::Text(TextStyle::Normal, "hello".into()),
            MathNode::Text(TextStyle::Normal, " world".into()),
        ]);
        normalize_expr(&mut expr).unwrap();
        assert_eq!(expr.nodes.len(), 1);
        assert_eq!(
            expr.nodes[0],
            MathNode::Text(TextStyle::Normal, "hello world".into())
        );
    }

    #[test]
    fn no_merge_different_styles() {
        let mut expr = MathExpr::inline(vec![
            MathNode::Text(TextStyle::Normal, "a".into()),
            MathNode::Text(TextStyle::Bold, "b".into()),
        ]);
        normalize_expr(&mut expr).unwrap();
        assert_eq!(expr.nodes.len(), 2);
    }

    #[test]
    fn deeply_nested_rows() {
        let mut expr = MathExpr::inline(vec![MathNode::Row(vec![MathNode::Row(vec![
            MathNode::Row(vec![MathNode::Identifier("x".into())]),
        ])])]);
        normalize_expr(&mut expr).unwrap();
        assert_eq!(expr.nodes.len(), 1);
        assert_eq!(expr.nodes[0], MathNode::Identifier("x".into()));
    }

    #[test]
    fn normalize_inside_fraction() {
        let mut expr = MathExpr::inline(vec![MathNode::Fraction {
            kind: FractionKind::Normal,
            num: Box::new(MathNode::Row(vec![MathNode::Number("1".into())])),
            den: Box::new(MathNode::Row(vec![MathNode::Number("2".into())])),
            thickness: None,
        }]);
        normalize_expr(&mut expr).unwrap();
        if let MathNode::Fraction { num, den, .. } = &expr.nodes[0] {
            assert_eq!(**num, MathNode::Number("1".into()));
            assert_eq!(**den, MathNode::Number("2".into()));
        } else {
            panic!("expected Fraction");
        }
    }

    #[test]
    fn normalize_preserves_non_trivial_structure() {
        let mut expr = MathExpr::inline(vec![
            MathNode::Identifier("x".into()),
            MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
            MathNode::Identifier("y".into()),
        ]);
        normalize_expr(&mut expr).unwrap();
        assert_eq!(expr.nodes.len(), 3);
    }

    // ── Compact normalize equivalence tests ────────────────────────────
    #[test]
    fn normalize_heap_elides_empty_styled_prescript_before_following_script() {
        let mut expr = MathExpr::inline(vec![
            MathNode::Superscript {
                base: Box::new(MathNode::Row(Vec::new())),
                sup: Box::new(MathNode::Styled(TextStyle::Normal, Vec::new())),
            },
            MathNode::Identifier("x".into()),
            MathNode::Superscript {
                base: Box::new(MathNode::Row(Vec::new())),
                sup: Box::new(MathNode::Number("2".into())),
            },
        ]);
        normalize_expr(&mut expr).unwrap();
        // The trailing `{}^2` keeps its own empty base (TeX's `x{}^2`).
        assert_eq!(
            expr.nodes,
            vec![
                MathNode::Identifier("x".into()),
                MathNode::Superscript {
                    base: Box::new(MathNode::Row(Vec::new())),
                    sup: Box::new(MathNode::Number("2".into())),
                }
            ]
        );

        assert_normalize_equiv(MathExpr::inline(vec![
            MathNode::Superscript {
                base: Box::new(MathNode::Row(Vec::new())),
                sup: Box::new(MathNode::Styled(TextStyle::Normal, Vec::new())),
            },
            MathNode::Identifier("x".into()),
            MathNode::Superscript {
                base: Box::new(MathNode::Row(Vec::new())),
                sup: Box::new(MathNode::Number("2".into())),
            },
        ]));
    }

    /// Assert that normalizing via MathExpr and via CompactExpr produce the same result.
    fn assert_normalize_equiv(input: MathExpr) {
        // Path A: normalize MathExpr directly
        let mut path_a = input.clone();
        normalize_expr(&mut path_a).unwrap();

        // Path B: MathExpr → CompactExpr → normalize → MathExpr
        let mut compact = CompactExpr::from_math_expr(&input).unwrap();
        normalize_compact_expr(&mut compact).unwrap();
        let path_b = compact.to_math_expr().unwrap();

        assert_eq!(path_a, path_b, "normalize equivalence failed");
    }

    #[test]
    fn compact_flatten_nested_rows() {
        assert_normalize_equiv(MathExpr::inline(vec![
            MathNode::Identifier("a".into()),
            MathNode::Row(vec![
                MathNode::Identifier("b".into()),
                MathNode::Identifier("c".into()),
            ]),
            MathNode::Identifier("d".into()),
        ]));
    }

    #[test]
    fn compact_unwrap_single_child_row() {
        assert_normalize_equiv(MathExpr::inline(vec![MathNode::Row(vec![
            MathNode::Number("42".into()),
        ])]));
    }

    #[test]
    fn compact_remove_empty_rows() {
        assert_normalize_equiv(MathExpr::inline(vec![
            MathNode::Identifier("x".into()),
            MathNode::Row(vec![]),
            MathNode::Identifier("y".into()),
        ]));
    }

    #[test]
    fn compact_merge_adjacent_text() {
        assert_normalize_equiv(MathExpr::inline(vec![
            MathNode::Text(TextStyle::Normal, "hello".into()),
            MathNode::Text(TextStyle::Normal, " world".into()),
        ]));
    }

    /// Neither the name of a function nor its argument joins a neighbour, on
    /// the heap and compact entry points alike;
    /// runs away from U+2061 still join.
    #[test]
    fn application_parts_join_no_neighbour() {
        let text = |s: &str| MathNode::Text(TextStyle::Normal, s.into());
        let number = |s: &str| MathNode::Number(s.into());
        let apply = || MathNode::Symbol(SymbolKind::Ordinary, "\u{2061}".into());
        let x = || MathNode::Identifier("x".into());
        let cases = [
            // `\SS\I⁡d`, the fuzz repro, and its neighbours.
            (
                vec![text("\\SS"), text("\\I"), apply(), x()],
                vec![text("\\SS"), text("\\I"), apply(), x()],
            ),
            (
                vec![text("a"), text("b"), text("c"), apply(), x()],
                vec![text("ab"), text("c"), apply(), x()],
            ),
            (
                vec![number("12"), number("3"), apply(), x()],
                vec![number("12"), number("3"), apply(), x()],
            ),
            (
                vec![x(), apply(), text("a"), text("b"), text("c")],
                vec![x(), apply(), text("a"), text("bc")],
            ),
            (
                vec![x(), apply(), number("2"), number("3")],
                vec![x(), apply(), number("2"), number("3")],
            ),
            // In a chain the middle node is an argument and a name.
            (
                vec![x(), apply(), text("a"), text("b"), apply(), x()],
                vec![x(), apply(), text("a"), text("b"), apply(), x()],
            ),
            // Away from an application, runs join.
            (
                vec![x(), apply(), x(), text("a"), text("b")],
                vec![x(), apply(), x(), text("ab")],
            ),
            (vec![number("1"), number("2"), x()], vec![number("12"), x()]),
        ];
        for (input, expected) in cases {
            let mut heap = MathExpr::inline(input.clone());
            normalize_expr(&mut heap).unwrap();
            assert_eq!(heap.nodes, expected, "heap {input:?}");
            let mut compact =
                CompactExpr::from_math_expr(&MathExpr::inline(input.clone())).unwrap();
            normalize_compact_expr(&mut compact).unwrap();
            assert_eq!(
                compact.to_math_expr().unwrap().nodes,
                expected,
                "compact {input:?}"
            );
        }
    }

    /// In every list of up to seven nodes of all kinds, no two join where the
    /// U+2061 just beside makes one a name or an argument, and those after a
    /// U+2061 join only if it is the argument of one before it. (An argument
    /// after a style switch has no U+2061 just beside it, and joins.)
    #[test]
    fn nodes_join_only_where_neither_is_a_part_of_an_application() {
        const ROLES: [Role; 5] = [
            Role::Application,
            Role::Middle,
            Role::Empty,
            Role::Nothing,
            Role::Other,
        ];
        for len in 2..=7_u32 {
            for mut code in 0..ROLES.len().pow(len) {
                let roles: Vec<Role> = (0..len)
                    .map(|_| {
                        let role = ROLES[code % ROLES.len()];
                        code /= ROLES.len();
                        role
                    })
                    .collect();
                let arguments = arguments(roles.iter().copied());
                for at in 0..roles.len() - 1 {
                    let applies = |i: usize| roles.get(i) == Some(&Role::Application);
                    if roles[at] != Role::Other
                        || roles[at + 1] != Role::Other
                        || parts_application(roles.len(), at, |i| roles[i])
                    {
                        continue;
                    }
                    assert!(!applies(at + 2), "{roles:?} at {at}");
                    if at > 0 && applies(at - 1) {
                        assert!(!arguments[at], "{roles:?} at {at}");
                        let before = roles[..at - 1].iter().rev();
                        let before = before.copied().find(|&role| role != Role::Nothing);
                        assert_eq!(before, Some(Role::Application), "{roles:?} at {at}");
                    }
                }
            }
        }
    }

    /// The compact and the heap form join the same nodes, past a style switch
    /// between the applications and beside empty names.
    #[test]
    fn numbers_join_after_an_application_that_is_an_argument() {
        let number = |text: &str| MathNode::Number(text.into());
        let apply = || MathNode::Symbol(SymbolKind::Ordinary, "\u{2061}".into());
        let x = || MathNode::Identifier("x".into());
        let switch = || MathNode::StyleSwitch(1);
        let empty = || MathNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content: Box::new(MathNode::Row(Vec::new())),
        };
        for (before, joined) in [
            (vec![x(), apply()], false),
            (vec![x(), apply(), apply()], true),
            (vec![x(), apply(), apply(), apply()], false),
            (vec![x(), apply(), switch(), apply()], true),
            (vec![x(), apply(), switch(), apply(), apply()], false),
            (vec![apply(), apply()], false),
            (vec![empty(), apply(), apply()], false),
            (vec![x(), apply(), empty(), apply(), apply()], false),
        ] {
            let mut nodes = before.clone();
            nodes.extend([number("1"), number("2")]);
            let mut heap = nodes.clone();
            normalize_nodes_depth(&mut heap, 0);
            assert_eq!(heap.contains(&number("12")), joined, "heap: {before:?}");
            let expr = MathExpr::new(nodes, DisplayStyle::Block);
            let mut compact = CompactExpr::from_math_expr(&expr).unwrap();
            normalize_compact_expr(&mut compact).unwrap();
            let compact = compact.to_math_expr().unwrap();
            assert_eq!(
                compact.nodes.contains(&number("12")),
                joined,
                "compact: {before:?}"
            );
        }
    }

    /// LaTeX and MTEF have no application, and join its parts as any others.
    #[test]
    fn application_parts_join_where_arguments_are_not_kept() {
        let text = |s: &str| MathNode::Text(TextStyle::Normal, s.into());
        let apply = || MathNode::Symbol(SymbolKind::Ordinary, "\u{2061}".into());
        let input = vec![text("a"), text("b"), apply(), text("c"), text("d")];
        let joined = vec![text("ab"), apply(), text("cd")];
        type Normalize = fn(&mut CompactExpr) -> crate::error::Result<()>;
        let passes: [Normalize; 2] = [
            normalize_compact_expr_opening_arguments,
            normalize_compact_expr_keeping_identifiers,
        ];
        for normalize in passes {
            let mut compact =
                CompactExpr::from_math_expr(&MathExpr::inline(input.clone())).unwrap();
            normalize(&mut compact).unwrap();
            assert_eq!(compact.to_math_expr().unwrap().nodes, joined);
        }
    }

    /// `joins_next` predicts the merges: not into a name or an argument.
    #[test]
    fn joins_next_stops_at_application_parts() {
        let mut arena = AstArena::new();
        let mut text = |s: &str| {
            let sid = arena.push_str(s);
            arena.push_node(CompactNode::Text(TextStyle::Normal, sid))
        };
        let (a, b, c) = (text("a"), text("b"), text("c"));
        let apply = {
            let sid = arena.push_str("\u{2061}");
            arena.push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid))
        };
        assert!(joins_next(&arena, &[a, b, c, apply], 0));
        assert!(!joins_next(&arena, &[a, b, c, apply], 1));
        assert!(!joins_next(&arena, &[apply, a, b, c], 1));
        assert!(joins_next(&arena, &[apply, a, b, c], 2));
        assert!(!joins_next(&arena, &[a, b], 1));
    }

    #[test]
    fn merged_source_ranges_cover_all_mathml_runs() {
        let source = "<math><mn>1</mn><mn>2</mn></math>";
        let mut expr =
            MathmlReader::parse_compact(source, &Config::default().with_source_ranges(true))
                .unwrap()
                .expr;
        let roots = expr.arena.children(expr.roots).to_vec();
        assert_eq!(
            roots
                .iter()
                .filter_map(|&id| expr.arena.source_range(id))
                .collect::<Vec<_>>(),
            [
                crate::error::Span::new(6, 16),
                crate::error::Span::new(16, 26)
            ]
        );
        normalize_compact_expr(&mut expr).unwrap();
        let merged = expr.arena.children(expr.roots);
        assert_eq!(merged.len(), 1);
        assert_eq!(
            expr.arena.source_range(merged[0]),
            Some(crate::error::Span::new(6, 26))
        );
    }

    #[test]
    fn compact_no_merge_different_styles() {
        assert_normalize_equiv(MathExpr::inline(vec![
            MathNode::Text(TextStyle::Normal, "a".into()),
            MathNode::Text(TextStyle::Bold, "b".into()),
        ]));
    }

    #[test]
    fn compact_deeply_nested_rows() {
        assert_normalize_equiv(MathExpr::inline(vec![MathNode::Row(vec![MathNode::Row(
            vec![MathNode::Row(vec![MathNode::Identifier("x".into())])],
        )])]));
    }

    #[test]
    fn compact_normalize_inside_fraction() {
        assert_normalize_equiv(MathExpr::inline(vec![MathNode::Fraction {
            kind: FractionKind::Normal,
            num: Box::new(MathNode::Row(vec![MathNode::Number("1".into())])),
            den: Box::new(MathNode::Row(vec![MathNode::Number("2".into())])),
            thickness: None,
        }]));
    }

    #[test]
    fn compact_normalize_preserves_structure() {
        assert_normalize_equiv(MathExpr::inline(vec![
            MathNode::Identifier("x".into()),
            MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
            MathNode::Identifier("y".into()),
        ]));
    }

    #[test]
    fn compact_normalize_complex_expression() {
        // Nested expression with multiple normalizable patterns
        assert_normalize_equiv(MathExpr::block(vec![
            MathNode::Row(vec![MathNode::Identifier("x".into())]), // unwrap
            MathNode::Symbol(SymbolKind::Relation, "=".into()),
            MathNode::Fraction {
                kind: FractionKind::Normal,
                num: Box::new(MathNode::Row(vec![
                    // flatten inner Row + merge Text
                    MathNode::Text(TextStyle::Normal, "a".into()),
                    MathNode::Text(TextStyle::Normal, "b".into()),
                    MathNode::Row(vec![
                        MathNode::Identifier("c".into()),
                        MathNode::Row(vec![]), // remove empty
                    ]),
                ])),
                thickness: None,
                den: Box::new(MathNode::Row(vec![MathNode::Number("2".into())])), // unwrap,
            },
        ]));
    }

    /// Markup normalization scopes switches only in an arena that counted
    /// one: every reader, macro and package translation pushes them.
    #[test]
    fn switches_are_counted_by_every_reader() {
        const SOURCES: &[&str] = &[
            r"a + b",
            r"\sin{} x",
            r"\displaystyle x \textstyle y",
            r"\scriptscriptstyle x",
            r"\large x \small y",
            r"\color{red} x",
            r"\textcolor{blue}{x} + y",
            r"{\color{red}}x",
            r"\colorbox{yellow}{$x$}",
            r"\newcommand{\hl}[1]{{\color{red}#1}} \hl{x} y",
            r"\def\big{\displaystyle} \big x",
            r"\ce{H2O ->[\color{red} heat] H2 + O2}",
            r"\SI{9.8}{m/s^2}",
            r"\begin{pmatrix} \color{red} a & \scriptstyle b \\ c & d \end{pmatrix}",
            r"\frac{\displaystyle a}{\Large b}",
            r"\boxed{\color{green} x}",
        ];
        let check = |what: &str, result: crate::Result<crate::ConvertResult>| {
            let Ok(result) = result else { return };
            let arena = &result.compact_expr().arena;
            assert_eq!(arena.has_switches(), arena.scan_switches(), "{what}");
        };
        for source in SOURCES {
            let parsed = crate::from_latex(source);
            check(source, crate::from_latex(source));
            let Ok(parsed) = parsed else { continue };
            if let Ok(mathml) = parsed.to_mathml() {
                check(&mathml, crate::from_mathml(&mathml));
            }
            if let Ok(omml) = parsed.to_omml() {
                check(&omml, crate::from_omml(&omml));
            }
            if let Ok(unicode) = parsed.to_unicode_math() {
                check(&unicode, crate::from_unicode_math(&unicode));
            }
            if let Ok(mtef) = parsed.to_mtef() {
                check(&mtef, crate::from_mtef(&mtef));
            }
        }
        for mathml in [
            r#"<math><mstyle displaystyle="true"><mi>x</mi></mstyle><mi>y</mi></math>"#,
            r#"<math><mstyle mathsize="big"><mi>x</mi></mstyle></math>"#,
            r#"<math><mi mathcolor="red">x</mi><mi>y</mi></math>"#,
            r#"<math><mstyle scriptlevel="1"><mi>x</mi></mstyle></math>"#,
        ] {
            check(mathml, crate::from_mathml(mathml));
        }
        let counted = |source: &str| {
            crate::from_latex(source)
                .unwrap()
                .compact_expr()
                .arena
                .has_switches()
        };
        assert!(!counted("a + b"));
        assert!(counted(r"\color{red} x"));
        assert!(counted(r"\large x"));
        assert!(counted(r"\displaystyle x"));
    }
}
