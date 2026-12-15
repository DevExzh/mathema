use std::collections::HashMap;

use super::attrs::NodeAttrs;
use super::compact::{CompactNode, NodeId, NodeSpan, StrId};
use super::{ColumnAlign, MatrixKind, SpaceBasis, SpanBoundary};
use crate::error::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Provenance {
    SpaceBasis(SpaceBasis),
    Array(MatrixKind),
    EquationArray,
    Cases {
        right: bool,
        display: bool,
        starred: bool,
    },
    NativeArray(RuleDashes),
    MatrixPadding,
    CssPaint,
    DottedGroup,
}

/// The native table rules drawn dashed, parallel to an array's `col_seps`
/// and `row_seps` masks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RuleDashes {
    pub(crate) cols: u32,
    pub(crate) rows: u32,
}

type ProvenanceEntry = (NodeId, Provenance);

/// Authored table information that the compact rectangular grid cannot encode
/// in its node fields alone. This is sparse metadata, so ordinary expressions
/// pay only for the optional pointer in [`AstArena`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TableMetadata {
    pub(crate) row_lengths: Box<[u16]>,
    pub(crate) arraystretch_bits: Option<u64>,
    pub(crate) num_cols: u16,
    pub(crate) cell_count: u32,
    pub(crate) legacy_pct: u8,
}

/// Keep the overwhelmingly common single metadata entry in the arena itself.
/// A boxed map is allocated only when an arena needs a second distinct entry.
#[derive(Debug, Clone, Default)]
#[allow(clippy::box_collection)]
enum ProvenanceStore {
    #[default]
    Empty,
    Inline(ProvenanceEntry),
    Overflow(Box<HashMap<NodeId, Provenance>>),
}

impl ProvenanceStore {
    #[inline]
    fn insert(&mut self, id: NodeId, value: Provenance) {
        match self {
            Self::Empty => *self = Self::Inline((id, value)),
            Self::Inline((key, stored)) if *key == id => *stored = value,
            Self::Inline(first) => {
                *self = Self::Overflow(Box::new(HashMap::from([*first, (id, value)])));
            },
            Self::Overflow(map) => {
                map.insert(id, value);
            },
        }
    }

    #[inline]
    fn get(&self, id: NodeId) -> Option<Provenance> {
        match self {
            Self::Empty => None,
            Self::Inline((entry_id, value)) => (*entry_id == id).then_some(*value),
            Self::Overflow(map) => map.get(&id).copied(),
        }
    }

    #[inline]
    fn remove(&mut self, id: NodeId) {
        match self {
            Self::Empty => {},
            Self::Inline((entry_id, _)) if *entry_id == id => *self = Self::Empty,
            Self::Inline(_) => {},
            Self::Overflow(map) => {
                // Overflow starts with two entries and returns to inline as
                // soon as only one remains.
                if map.remove(&id).is_some() && map.len() == 1 {
                    let (&key, &value) = map.iter().next().expect("one provenance entry");
                    *self = Self::Inline((key, value));
                }
            },
        }
    }

    #[inline]
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Overflow(map) => {
                size_of::<HashMap<NodeId, Provenance>>()
                    + map.capacity() * size_of::<ProvenanceEntry>()
            },
            _ => 0,
        }
    }
}

/// The attributes of the nodes that have some. Boxed in the arena, which is
/// moved more often than it has any.
#[derive(Debug, Clone, Default)]
struct AttrStore(HashMap<NodeId, NodeAttrs, super::compact::NodeIdBuildHasher>);

/// Arena-based storage for compact AST nodes.
///
/// Nodes, child references, and UTF-8 text each occupy a contiguous buffer.
/// `NodeId` selects a node, `NodeSpan` selects a range of child references,
/// and `StrId` locates a string through its byte offsets. This layout avoids
/// per-node heap allocations.
///
/// An `AstArena` is short-lived (one per `convert()` call). Dead nodes left by
/// normalization are unreachable garbage and are never reclaimed — the entire
/// arena is dropped at the end of the pipeline.
#[derive(Debug, Clone)]
pub struct AstArena {
    pub(super) checked: super::GraphCache,
    nodes: Vec<CompactNode>,
    /// Reader-wide cap on nodes created in this arena. `usize::MAX` disables
    /// the parser-only cap for ordinary caller-built arenas.
    node_limit: usize,
    /// Set when a reader tried to create more nodes than its configured cap.
    node_overflow: bool,
    /// Sparse provenance for explicitly typed spaces and parsed table forms.
    provenance: ProvenanceStore,
    /// Optional source byte ranges for parsed nodes. This remains unallocated
    /// unless a reader is configured to retain source provenance.
    #[allow(clippy::box_collection)]
    source_ranges: Option<Box<HashMap<NodeId, Span>>>,
    #[allow(clippy::box_collection)]
    table_metadata: Option<Box<HashMap<NodeId, TableMetadata>>>,
    /// Typesetting attributes of the nodes that have any.
    attrs: Option<Box<AttrStore>>,
    children: Vec<NodeId>,
    strings: String,
    /// Byte offsets into `strings`. String `i` spans `strings[str_starts[i]..str_starts[i+1]]`.
    /// Always has one more entry than the number of interned strings.
    str_starts: Vec<u32>,
    /// Set when [`push_children_deferred`](Self::push_children_deferred)
    /// refused a list; reported by [`check_limits`](Self::check_limits).
    list_overflow: bool,
    /// Set when [`push_node`](Self::push_node) or [`push_str`](Self::push_str)
    /// refused to grow past the 32-bit index space; reported by
    /// [`check_limits`](Self::check_limits).
    size_overflow: bool,
    /// See [`has_size_scale`](Self::has_size_scale).
    has_size_scale: bool,
    /// See [`has_switches`](Self::has_switches).
    has_switches: bool,
    /// [`MAX_ENTRIES`](Self::MAX_ENTRIES), lowered by tests.
    entry_limit: usize,
}

impl AstArena {
    /// Create a new, empty arena with no pre-allocated capacity.
    #[must_use]
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            checked: Default::default(),
            node_limit: usize::MAX,
            node_overflow: false,
            provenance: ProvenanceStore::default(),
            source_ranges: None,
            table_metadata: None,
            attrs: None,
            children: Vec::new(),
            strings: String::new(),
            str_starts: vec![0],
            list_overflow: false,
            size_overflow: false,
            has_size_scale: false,
            has_switches: false,
            entry_limit: Self::MAX_ENTRIES,
        }
    }

    /// Create an empty arena with pre-allocated capacity for `nodes` nodes,
    /// `children` child references, and `strings` bytes of interned string data.
    #[must_use]
    pub fn with_capacity(nodes: usize, children: usize, strings: usize) -> Self {
        let mut str_starts = Vec::with_capacity(nodes.min(strings) + 1);
        str_starts.push(0);
        Self {
            nodes: Vec::with_capacity(nodes),
            checked: Default::default(),
            node_limit: usize::MAX,
            node_overflow: false,
            provenance: ProvenanceStore::default(),
            source_ranges: None,
            table_metadata: None,
            attrs: None,
            children: Vec::with_capacity(children),
            strings: String::with_capacity(strings),
            str_starts,
            list_overflow: false,
            size_overflow: false,
            has_size_scale: false,
            has_switches: false,
            entry_limit: Self::MAX_ENTRIES,
        }
    }

    /// Create an arena with an optional cap on the number of nodes it may
    /// store. The node capacity is capped before allocation as well, so a
    /// small configured limit cannot be defeated by a large input-size
    /// heuristic.
    pub(crate) fn with_capacity_and_node_limit(
        nodes: usize,
        children: usize,
        strings: usize,
        node_limit: Option<usize>,
    ) -> Self {
        let nodes = node_limit.map_or(nodes, |limit| nodes.min(limit));
        // These are only parser heuristics. Keep them proportional to the
        // node budget too, so a low limit does not still reserve a large
        // input-sized child/string buffer before the first node is built.
        let heuristic = |capacity: usize, per_node: usize| {
            node_limit.map_or(capacity, |limit| {
                capacity.min(limit.saturating_mul(per_node))
            })
        };
        let mut arena = Self::with_capacity(nodes, heuristic(children, 8), heuristic(strings, 16));
        arena.node_limit = node_limit.unwrap_or(usize::MAX);
        arena
    }

    /// Reserve room for about `nodes` more nodes, `children` more child list
    /// entries and `strings` more string bytes, within the node budget as
    /// [`with_capacity_and_node_limit`](Self::with_capacity_and_node_limit)
    /// keeps its reserve.
    pub(crate) fn reserve_within_node_limit(
        &mut self,
        nodes: usize,
        children: usize,
        strings: usize,
    ) {
        let left = self.node_limit.saturating_sub(self.nodes.len());
        let nodes = nodes.min(left);
        self.nodes.reserve(nodes);
        self.children.reserve(children.min(left.saturating_mul(8)));
        self.strings.reserve(strings.min(left.saturating_mul(16)));
        self.str_starts.reserve(nodes.min(strings));
    }

    /// Create an empty arena with an optional node cap.
    pub(crate) fn with_node_limit(node_limit: Option<usize>) -> Self {
        let mut arena = Self::new();
        arena.node_limit = node_limit.unwrap_or(usize::MAX);
        arena
    }

    /// Remove a parser-only node cap after the parser has checked it.
    ///
    /// Parsed arenas must remain editable: normalization, writers and callers
    /// may legitimately create additional nodes after input validation.
    pub(crate) fn clear_node_limit(&mut self) {
        self.node_limit = usize::MAX;
        self.node_overflow = false;
    }

    // ── Safe builder API ───────────────────────────────────────────────

    /// The most nodes, child references or string bytes an arena can hold:
    /// they are indexed with 32 bits.
    pub const MAX_ENTRIES: usize = u32::MAX as usize - 1;

    /// The most nodes a reader reserves ahead of what it has read, beyond
    /// what an input-sized estimate already gave: about 128 KiB of nodes.
    /// Input that holds no more math than padding then commits no more
    /// memory than a small formula; a larger formula grows the arena.
    pub(crate) const EAGER_RESERVE_NODES: usize = 4096;

    /// Push a node into the arena and return its `NodeId`.
    ///
    /// An arena that already holds its configured node limit stores one empty
    /// row as a temporary sentinel, returns that id for the refused node and
    /// remembers the failure. Further pushes return the same sentinel without
    /// growing the arena. [`check_limits`](Self::check_limits) reports the
    /// failure before the arena can be handed out.
    ///
    /// An arena that already holds [`MAX_ENTRIES`](Self::MAX_ENTRIES) nodes
    /// stores nothing, returns the id of its last node and remembers the
    /// failure, which [`check_limits`](Self::check_limits) reports.
    #[inline]
    pub fn push_node(&mut self, node: CompactNode) -> NodeId {
        let id = self.nodes.len();
        if id < self.node_limit.min(self.entry_limit) {
            self.has_size_scale |= matches!(node, CompactNode::SizeScale(_));
            self.has_switches |= matches!(
                node,
                CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_) | CompactNode::Color { .. }
            );
            self.nodes.push(node);
            return NodeId::new(id as u32);
        }
        self.push_node_overflow(id)
    }

    /// Handle the rare node/arena ceiling path out of the inlined builder.
    #[cold]
    #[inline(never)]
    fn push_node_overflow(&mut self, id: usize) -> NodeId {
        if id >= self.node_limit {
            if self.node_overflow {
                return NodeId::new(self.nodes.len().saturating_sub(1) as u32);
            }
            self.node_overflow = true;
            if id < self.entry_limit {
                // Keep one valid ID for in-flight parser references. The
                // reader reports the typed failure before returning an arena.
                self.nodes.push(CompactNode::Row(NodeSpan::EMPTY));
                return NodeId::new(id as u32);
            }
        }
        self.size_overflow = true;
        if id == 0 {
            NodeId::new(0)
        } else {
            NodeId::new((id - 1) as u32)
        }
    }

    /// Whether a size declaration was pushed. One stored through
    /// [`node_mut`](Self::node_mut) is not counted.
    pub(crate) fn has_size_scale(&self) -> bool {
        self.has_size_scale
    }

    /// Whether a style switch, size switch or color was pushed: without one,
    /// markup normalization has no switch's run to scope. Only
    /// [`push_node`](Self::push_node) adds nodes, and the crate writes none
    /// of these through [`node_mut`](Self::node_mut) (a copy of a node already
    /// in the arena is counted), so in an arena a reader built this is set
    /// whenever the arena holds one; see [`scan_switches`](Self::scan_switches).
    #[inline]
    pub(crate) fn has_switches(&self) -> bool {
        self.has_switches
    }

    /// Whether the arena holds a style switch, size switch or color, found by
    /// a full scan: what [`has_switches`](Self::has_switches) stands for.
    pub(crate) fn scan_switches(&self) -> bool {
        self.nodes.iter().any(|node| {
            matches!(
                node,
                CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_) | CompactNode::Color { .. }
            )
        })
    }

    /// Push a spacing node while retaining its source unit basis.
    #[inline]
    pub fn push_space(&mut self, width: crate::ast::Rational, basis: SpaceBasis) -> NodeId {
        let before = self.nodes.len();
        let id = self.push_node(CompactNode::Space(width));
        if self.nodes.len() != before {
            self.provenance.insert(id, Provenance::SpaceBasis(basis));
        }
        id
    }

    /// MathML colour names use CSS definitions. Bare names supplied by TeX
    /// or by an AST caller can instead refer to a case-sensitive xcolor name.
    pub(crate) fn push_css_paint(&mut self, node: CompactNode) -> NodeId {
        let before = self.nodes.len();
        let id = self.push_node(node);
        if self.nodes.len() != before {
            self.provenance.insert(id, Provenance::CssPaint);
        }
        id
    }

    pub(crate) fn has_css_paint(&self, id: NodeId) -> bool {
        matches!(self.provenance.get(id), Some(Provenance::CssPaint))
    }

    /// Mark the row `id` as a LaTeX brace group with dots in its list, which
    /// amsmath sets by the token after them: `{x\cdots}`, where `}` follows,
    /// is not `x\cdots`.
    pub(crate) fn mark_dotted_group(&mut self, id: NodeId) {
        self.provenance.insert(id, Provenance::DottedGroup);
    }

    pub(crate) fn is_dotted_group(&self, id: NodeId) -> bool {
        matches!(self.provenance.get(id), Some(Provenance::DottedGroup))
    }

    /// Intern a string and return its `StrId`.
    ///
    /// When the string data would grow past
    /// [`MAX_ENTRIES`](Self::MAX_ENTRIES) bytes, an empty string is interned
    /// instead and the failure is remembered for
    /// [`check_limits`](Self::check_limits).
    #[inline]
    pub fn push_str(&mut self, s: &str) -> StrId {
        self.store_string(s.len(), |pool| pool.push_str(s))
    }

    pub(crate) fn push_span_boundaries(&mut self, boundaries: &[SpanBoundary]) -> StrId {
        if boundaries.is_empty() {
            return StrId::EMPTY;
        }
        let bytes = boundaries
            .iter()
            .fold(0usize, |total, b| total.saturating_add(b.latex().len()));
        self.store_string(bytes, |pool| {
            pool.reserve(bytes);
            for boundary in boundaries {
                pool.push_str(boundary.latex());
            }
        })
    }

    #[inline]
    fn store_string(&mut self, bytes: usize, append: impl FnOnce(&mut String)) -> StrId {
        let id = self.str_starts.len() - 1;
        if id >= self.entry_limit {
            self.size_overflow = true;
            return StrId::EMPTY;
        }
        if bytes > self.entry_limit.saturating_sub(self.strings.len()) {
            self.size_overflow = true;
        } else {
            append(&mut self.strings);
        }
        self.str_starts.push(self.strings.len() as u32);
        StrId::new(id as u32)
    }

    /// Join `id`, the string interned before the last, to the last, without
    /// copying either: the last then holds both and `id` is empty. Returns
    /// the last string, or none where `id` is not the one before it.
    ///
    /// The caller must own both strings: no other node or list may refer to
    /// either, since one changes and the other is emptied in place.
    pub(crate) fn join_last_strings(&mut self, id: StrId) -> Option<StrId> {
        let count = self.str_starts.len() - 1;
        if count < 2 || id.index() != count - 2 {
            return None;
        }
        self.checked.clear();
        self.str_starts[count - 1] = self.str_starts[count - 2];
        Some(StrId::new((count - 1) as u32))
    }

    /// The most children one node can hold (a span length is 16 bits).
    pub const MAX_CHILDREN: usize = u16::MAX as usize;

    /// Bound a rectangular cell span before allocating padding for ragged input.
    pub(crate) fn array_stride_deferred(&mut self, rows: usize, width: usize) -> Option<u16> {
        let stride = width.max(1);
        if stride > Self::MAX_CHILDREN || rows > Self::MAX_CHILDREN / stride {
            self.list_overflow = true;
            None
        } else {
            Some(stride as u16)
        }
    }

    /// Push a contiguous span of child `NodeId`s and return the `NodeSpan`.
    ///
    /// # Errors
    ///
    /// [`Error::LimitExceeded`](crate::Error::LimitExceeded) with
    /// [`LimitKind::ListLength`](crate::LimitKind::ListLength) when `ids` is
    /// longer than [`MAX_CHILDREN`](Self::MAX_CHILDREN): a span stores its
    /// length in 16 bits, so a longer list cannot be represented.
    #[inline]
    pub fn push_children(&mut self, ids: &[NodeId]) -> crate::error::Result<NodeSpan> {
        let Ok(len) = u16::try_from(ids.len()) else {
            return Err(crate::error::Error::LimitExceeded {
                kind: crate::error::LimitKind::ListLength,
                limit: Self::MAX_CHILDREN,
            });
        };
        let start = self.children.len();
        if ids.len() > self.entry_limit.saturating_sub(start) {
            return Err(crate::error::Error::LimitExceeded {
                kind: crate::error::LimitKind::ArenaSize,
                limit: self.entry_limit,
            });
        }
        self.children.extend_from_slice(ids);
        Ok(NodeSpan::new(start as u32, len))
    }

    /// Check whether `additional` nodes can be created without exceeding the
    /// configured reader budget. Callers use this before reserving large
    /// temporary vectors for generated table cells.
    pub(crate) fn ensure_node_budget(&self, additional: usize) -> crate::error::Result<()> {
        if self.node_limit != usize::MAX
            && (self.node_overflow || additional > self.node_limit.saturating_sub(self.nodes.len()))
        {
            return Err(crate::error::Error::LimitExceeded {
                kind: crate::error::LimitKind::Nodes,
                limit: self.node_limit,
            });
        }
        Ok(())
    }

    /// Push a span like [`push_children`](Self::push_children), for builders
    /// that cannot return an error at the point of the call (parser
    /// combinators, recursive conversions). A list that is too long is not
    /// stored: the span is empty and the arena remembers the failure, which
    /// [`check_limits`](Self::check_limits) reports. Every builder that uses
    /// this must call `check_limits` before handing the arena out.
    pub fn push_children_deferred(&mut self, ids: &[NodeId]) -> NodeSpan {
        match self.push_children(ids) {
            Ok(span) => span,
            Err(crate::error::Error::LimitExceeded {
                kind: crate::error::LimitKind::ArenaSize,
                ..
            }) => {
                self.size_overflow = true;
                NodeSpan::EMPTY
            },
            Err(_) => {
                self.list_overflow = true;
                NodeSpan::EMPTY
            },
        }
    }

    /// Report a list refused by
    /// [`push_children_deferred`](Self::push_children_deferred), or a node or
    /// string refused by [`push_node`](Self::push_node) or
    /// [`push_str`](Self::push_str). Every builder must call this before
    /// handing the arena out.
    ///
    /// # Errors
    ///
    /// [`Error::LimitExceeded`](crate::Error::LimitExceeded) with
    /// [`LimitKind::Nodes`](crate::LimitKind::Nodes),
    /// [`LimitKind::ArenaSize`](crate::LimitKind::ArenaSize), or
    /// [`LimitKind::ListLength`](crate::LimitKind::ListLength).
    pub fn check_limits(&self) -> crate::error::Result<()> {
        if self.node_limit != usize::MAX && self.node_overflow {
            return Err(crate::error::Error::LimitExceeded {
                kind: crate::error::LimitKind::Nodes,
                limit: self.node_limit,
            });
        }
        if self.size_overflow {
            return Err(crate::error::Error::LimitExceeded {
                kind: crate::error::LimitKind::ArenaSize,
                limit: self.entry_limit,
            });
        }
        if self.list_overflow {
            return Err(crate::error::Error::LimitExceeded {
                kind: crate::error::LimitKind::ListLength,
                limit: Self::MAX_CHILDREN,
            });
        }
        Ok(())
    }

    // ── Accessors (bounds-checked; handles trusted) ─────────────────────

    /// Return a shared reference to the node identified by `id`.
    ///
    /// # Trust precondition
    ///
    /// This is a low-level accessor for handles that came from this arena: a
    /// reader's result, a value this arena returned, or an expression checked
    /// with [`validate_compact_depth`](crate::ast::validate_compact_depth). It
    /// does not validate the handle. An out-of-range handle panics, and an
    /// in-range one copied from another arena silently names this arena's
    /// entry. For unverified handles use [`Self::try_node`], and pass an
    /// application-built expression to the checked readers, writers and
    /// renderers, which validate it first (see
    /// [Limits and resources](https://github.com/DevExzh/mathema/blob/main/docs/limits.md#application-built-asts)).
    ///
    /// # Panics
    ///
    /// Panics if `id` is [`NodeId::NONE`] or not below
    /// [`node_count`](Self::node_count). Use [`Self::try_node`] for a handle
    /// that did not come from this arena.
    #[inline]
    pub fn node(&self, id: NodeId) -> &CompactNode {
        &self.nodes[id.index()]
    }

    /// Look through colour and singleton rows when inspecting an operator.
    pub(crate) fn operator_core(&self, mut id: NodeId) -> NodeId {
        loop {
            match *self.node(id) {
                CompactNode::Color { content, .. } => id = content,
                CompactNode::Row(span) => {
                    let &[child] = self.children(span) else {
                        return id;
                    };
                    id = child;
                },
                _ => return id,
            }
        }
    }

    /// Return a node when `id` is a valid handle for this arena.
    ///
    /// Handles are arena-local. An id copied from another arena can still be
    /// in range here and therefore cannot be distinguished from a local id by
    /// this method. Use the checked accessors whenever a handle did not come
    /// directly from this arena, and validate the complete expression before
    /// writing or rendering it.
    #[inline]
    pub fn try_node(&self, id: NodeId) -> Option<&CompactNode> {
        id.is_some().then(|| self.nodes.get(id.index())).flatten()
    }

    /// Return a mutable reference to the node identified by `id`.
    ///
    /// What is written there can be another node altogether, so the node's
    /// typesetting attributes are removed; see [`attrs`](Self::attrs) and
    /// [`add_attrs`](Self::add_attrs) to keep them.
    ///
    /// # Trust precondition
    ///
    /// This is a low-level accessor for handles that came from this arena: a
    /// reader's result, a value this arena returned, or an expression checked
    /// with [`validate_compact_depth`](crate::ast::validate_compact_depth). It
    /// does not validate the handle. An out-of-range handle panics, and an
    /// in-range one copied from another arena silently names this arena's
    /// entry. For unverified handles use [`Self::try_node_mut`], and pass an
    /// application-built expression to the checked readers, writers and
    /// renderers, which validate it first (see
    /// [Limits and resources](https://github.com/DevExzh/mathema/blob/main/docs/limits.md#application-built-asts)).
    ///
    /// # Panics
    ///
    /// Panics if `id` is [`NodeId::NONE`] or not below
    /// [`node_count`](Self::node_count). Use [`Self::try_node_mut`] for a
    /// handle that did not come from this arena.
    #[inline]
    pub fn node_mut(&mut self, id: NodeId) -> &mut CompactNode {
        if let Some(store) = &mut self.attrs {
            store.0.remove(&id);
            if store.0.is_empty() {
                self.attrs = None;
            }
        }
        if let Some(ranges) = &mut self.source_ranges {
            ranges.remove(&id);
        }
        if let Some(store) = &mut self.table_metadata {
            store.remove(&id);
            if store.is_empty() {
                self.table_metadata = None;
            }
        }
        self.node_mut_in_place(id)
    }

    /// Like [`Self::node_mut`], clearing attributes and provenance on
    /// replacement, but returns `None` for an out-of-bounds handle.
    pub fn try_node_mut(&mut self, id: NodeId) -> Option<&mut CompactNode> {
        self.try_node(id)?;
        Some(self.node_mut(id))
    }

    /// Return a mutable node in place when `id` is valid for this arena.
    ///
    /// This edit path preserves the node's typesetting attributes and source
    /// provenance. It is intended for edits that keep the node's semantic
    /// role, such as changing the interned string of an identifier. Replacing
    /// a node with a different role can make attached metadata inappropriate,
    /// so callers making that kind of structural edit should use
    /// [`node_mut`](Self::node_mut), which removes the attributes first.
    ///
    /// As with [`try_node`](Self::try_node), an in-range id from another arena
    /// cannot be identified as foreign. Handles remain local to their arena.
    #[inline]
    pub fn try_node_mut_in_place(&mut self, id: NodeId) -> Option<&mut CompactNode> {
        self.checked.clear();
        id.is_some()
            .then(|| self.nodes.get_mut(id.index()))
            .flatten()
    }

    /// Like [`node_mut`](Self::node_mut) for an edit that leaves the node
    /// what it is.
    #[inline]
    pub(crate) fn node_mut_in_place(&mut self, id: NodeId) -> &mut CompactNode {
        self.checked.clear();
        &mut self.nodes[id.index()]
    }

    /// Every node in the arena, reachable or not.
    #[inline]
    pub(crate) fn nodes(&self) -> &[CompactNode] {
        &self.nodes
    }

    /// Every node in the arena, reachable or not, to change in place.
    #[inline]
    pub(crate) fn nodes_mut(&mut self) -> &mut [CompactNode] {
        self.checked.clear();
        &mut self.nodes
    }

    /// Whether any interned string contains `needle`.
    #[inline]
    pub(crate) fn strings_contain(&self, needle: char) -> bool {
        // A byte search first, which is cheaper than the string search on
        // the short strings of most trees.
        let mut utf8 = [0; 4];
        let last = *needle
            .encode_utf8(&mut utf8)
            .as_bytes()
            .last()
            .unwrap_or(&0);
        self.strings.as_bytes().contains(&last) && self.strings.contains(needle)
    }

    /// Replace a node by an existing node that it held or stands for,
    /// preserving its source metadata when normalization unwraps a group or
    /// elides an empty script field.
    pub(crate) fn replace_from(&mut self, destination: NodeId, source: NodeId) {
        self.checked.clear();
        if destination == source {
            return;
        }
        self.nodes[destination.index()] = self.nodes[source.index()];
        if self.attrs.is_some() {
            // The wrapper's attributes applied to what it held.
            let mut outer = self.attrs(destination).cloned().unwrap_or_default();
            outer.glyph_size = None;
            let inner = self.attrs(source).cloned().unwrap_or_default();
            let merged = inner.or(&outer);
            if let Some(store) = &mut self.attrs {
                store.0.remove(&destination);
            }
            self.add_attrs_trusted(destination, &merged);
        }
        if !matches!(self.provenance, ProvenanceStore::Empty) {
            if let Some(provenance) = self.provenance.get(source) {
                self.provenance.insert(destination, provenance);
            } else {
                self.provenance.remove(destination);
            }
        }
        if self.source_ranges.is_some() {
            if let Some(span) = self
                .source_ranges
                .as_ref()
                .and_then(|ranges| ranges.get(&source).copied())
            {
                self.source_ranges
                    .get_or_insert_with(Default::default)
                    .insert(destination, span);
            } else if let Some(ranges) = &mut self.source_ranges {
                ranges.remove(&destination);
            }
        }
        if let Some(metadata) = self
            .table_metadata
            .as_ref()
            .and_then(|store| store.get(&source).cloned())
        {
            self.table_metadata
                .get_or_insert_with(Default::default)
                .insert(destination, metadata);
        } else if let Some(store) = &mut self.table_metadata {
            store.remove(&destination);
        }
    }

    /// Copy the subtree at `id` into new nodes and lists, each with the
    /// attributes, provenance, source range and table metadata of the node
    /// it copies, and return the copy's root. Children are copied before
    /// their parent, as a parser makes them. Strings are shared. A node or
    /// list past a limit is refused as [`push_node`](Self::push_node) and
    /// [`push_children_deferred`](Self::push_children_deferred) refuse it;
    /// the caller checks the limits.
    pub(crate) fn copy_subtree(&mut self, id: NodeId) -> NodeId {
        if id.is_none() || id.index() >= self.nodes.len() {
            return id;
        }
        let mut node = self.nodes[id.index()];
        self.copy_handles(&mut node);
        self.copy_node(id, node)
    }

    /// Store a node with the metadata of `id`. Handles in `node` may
    /// already have been rewritten, or may still refer to shared children.
    pub(super) fn copy_node(&mut self, id: NodeId, node: CompactNode) -> NodeId {
        let copy = self.push_node(node);
        if self.node_overflow || self.size_overflow {
            // Refused: the id is that of an existing node.
            return copy;
        }
        if let Some(attrs) = self.attrs(id).cloned() {
            self.attrs.get_or_insert_default().0.insert(copy, attrs);
        }
        self.copy_provenance(id, copy);
        if let Some(span) = self.source_range(id) {
            self.source_ranges
                .get_or_insert_with(Default::default)
                .insert(copy, span);
        }
        if let Some(metadata) = self
            .table_metadata
            .as_ref()
            .and_then(|store| store.get(&id).cloned())
        {
            self.table_metadata
                .get_or_insert_with(Default::default)
                .insert(copy, metadata);
        }
        copy
    }

    /// Replace each child handle of `node` with a copy of its subtree.
    fn copy_handles(&mut self, node: &mut CompactNode) {
        match node {
            CompactNode::Number(_)
            | CompactNode::Identifier(_)
            | CompactNode::Operator { .. }
            | CompactNode::Symbol(..)
            | CompactNode::Text(..)
            | CompactNode::Space(_)
            | CompactNode::Newline
            | CompactNode::Middle(_)
            | CompactNode::ColAlign(_)
            | CompactNode::Rule { .. }
            | CompactNode::StyleSwitch(_)
            | CompactNode::SizeScale(_) => {},
            CompactNode::Row(span)
            | CompactNode::Fenced { content: span, .. }
            | CompactNode::Styled(_, span)
            | CompactNode::UndefinedCommand {
                arguments: span, ..
            } => *span = self.copy_span(*span),
            CompactNode::Array {
                col_aligns, cells, ..
            } => {
                *col_aligns = self.copy_span(*col_aligns);
                *cells = self.copy_span(*cells);
            },
            CompactNode::Subscript { base, sub: other }
            | CompactNode::Superscript { base, sup: other }
            | CompactNode::Overscript {
                base, over: other, ..
            }
            | CompactNode::Underscript {
                base, under: other, ..
            }
            | CompactNode::Fraction {
                num: base,
                den: other,
                ..
            }
            | CompactNode::Root {
                index: base,
                radicand: other,
            } => {
                *base = self.copy_subtree(*base);
                *other = self.copy_subtree(*other);
            },
            CompactNode::SubSup { base, sub, sup }
            | CompactNode::PreScripts {
                base,
                pre_sub: sub,
                pre_sup: sup,
            }
            | CompactNode::UnderOver {
                base,
                under: sub,
                over: sup,
                ..
            }
            | CompactNode::Nary {
                body: base,
                sub,
                sup,
                ..
            } => {
                *base = self.copy_subtree(*base);
                *sub = self.copy_subtree(*sub);
                *sup = self.copy_subtree(*sup);
            },
            CompactNode::MathChoice {
                display,
                text,
                script,
                script_script,
            } => {
                for slot in [display, text, script, script_script] {
                    *slot = self.copy_subtree(*slot);
                }
            },
            CompactNode::Sqrt(content)
            | CompactNode::Accent { base: content, .. }
            | CompactNode::AlignedCell { content, .. }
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
                *content = self.copy_subtree(*content);
            },
        }
    }

    /// Copy each subtree of a list into a new list (an empty list is kept).
    pub(super) fn copy_span(&mut self, span: NodeSpan) -> NodeSpan {
        if span.is_empty() {
            return span;
        }
        let ids: Vec<NodeId> = self.children(span).to_vec();
        let copies: Vec<NodeId> = ids.into_iter().map(|id| self.copy_subtree(id)).collect();
        self.push_children_deferred(&copies)
    }

    // ── Typesetting attributes ─────────────────────────────────────────

    /// Whether any node has typesetting attributes.
    #[inline]
    #[must_use]
    pub fn has_attrs(&self) -> bool {
        self.attrs.is_some()
    }

    /// Whether any node has a font size: attributes other than an author's
    /// stretch, which only MathML writes.
    #[must_use]
    pub(crate) fn has_sizes(&self) -> bool {
        self.attrs.as_ref().is_some_and(|store| {
            store
                .0
                .values()
                .any(|attrs| attrs.size.is_some() || attrs.glyph_size.is_some())
        })
    }

    /// The typesetting attributes of a node, if it has any of its own.
    #[inline]
    #[must_use]
    pub fn attrs(&self, id: NodeId) -> Option<&NodeAttrs> {
        self.attrs.as_ref()?.0.get(&id)
    }

    /// Give a node typesetting attributes; those it already has win. The
    /// attributes of a `Row`, which is only a list, go to each of its
    /// children, so that rows can be opened and unwrapped freely.
    ///
    /// # Errors
    ///
    /// The attributes follow lists and table cells only. A bad node or list
    /// handle or a cycle on that path returns [`crate::Error::Unsupported`]
    /// before any attribute changes. A node the path reaches twice gets its
    /// attributes once.
    pub fn add_attrs(&mut self, id: NodeId, attrs: &NodeAttrs) -> crate::Result<()> {
        let invalid =
            |what: &str| crate::Error::Unsupported(format!("invalid compact AST: {what}"));
        // Depth-first over the path: `false` on entry, `true` on exit.
        let mut open = std::collections::HashMap::new();
        let mut pending = vec![(id, false)];
        let mut twice = false;
        while let Some((next, exit)) = pending.pop() {
            if exit {
                open.insert(next, false);
                continue;
            }
            match open.get(&next) {
                Some(true) => return Err(invalid("cyclic node reference")),
                Some(false) => {
                    twice = true;
                    continue;
                },
                None => {},
            }
            open.insert(next, true);
            pending.push((next, true));
            let node = *self
                .try_node(next)
                .ok_or_else(|| invalid("node reference belongs to another arena"))?;
            match node {
                CompactNode::Row(span) => pending.extend(
                    self.try_children(span)
                        .ok_or_else(|| invalid("child span is outside its arena"))?
                        .iter()
                        .map(|&child| (child, false)),
                ),
                CompactNode::AlignedCell { content, .. }
                | CompactNode::SpannedCell { content, .. } => pending.push((content, false)),
                _ => {},
            }
        }
        let seen: Vec<NodeId> = open.into_keys().collect();
        if !twice {
            self.add_attrs_trusted(id, attrs);
            return Ok(());
        }
        // A node reached twice gets its attributes once.
        let valid = NodeAttrs {
            size: attrs.size.filter(|size| size.is_valid()),
            glyph_size: attrs.glyph_size.filter(|size| size.is_valid()),
            stretchy: attrs.stretchy,
        };
        let inner = NodeAttrs {
            glyph_size: None,
            ..valid.clone()
        };
        for next in seen {
            let attrs = if next == id { &valid } else { &inner };
            if !matches!(
                self.node(next),
                CompactNode::Row(_)
                    | CompactNode::AlignedCell { .. }
                    | CompactNode::SpannedCell { .. }
            ) {
                self.add_attrs_trusted(next, attrs);
            }
        }
        Ok(())
    }

    // Reader construction and rewrites of already checked trees. Validating
    // the entire arena for each leaf during parsing would be quadratic.
    pub(crate) fn add_attrs_trusted(&mut self, id: NodeId, attrs: &NodeAttrs) {
        let valid = NodeAttrs {
            size: attrs.size.filter(|size| size.is_valid()),
            glyph_size: attrs.glyph_size.filter(|size| size.is_valid()),
            stretchy: attrs.stretchy,
        };
        let attrs = &valid;
        // A refused push returns the last existing id (see `push_node`).
        if attrs.is_empty() || self.size_overflow {
            return;
        }
        // A sign's size is not that of what a list or cell holds.
        let inner = NodeAttrs {
            glyph_size: None,
            ..attrs.clone()
        };
        let mut pending = vec![(id, attrs)];
        while let Some((id, attrs)) = pending.pop() {
            if attrs.is_empty() {
                continue;
            }
            match *self.node(id) {
                CompactNode::Row(span) => {
                    pending.extend(self.children(span).iter().map(|&id| (id, &inner)));
                },
                // The wrapper of a table cell, which writers look for.
                CompactNode::AlignedCell { content, .. }
                | CompactNode::SpannedCell { content, .. } => pending.push((content, &inner)),
                // These draw nothing and stand for no text.
                CompactNode::StyleSwitch(_)
                | CompactNode::SizeScale(_)
                | CompactNode::Newline
                | CompactNode::ColAlign(_)
                | CompactNode::Middle(_) => {},
                _ => {
                    let store = self.attrs.get_or_insert_default();
                    let own = store.0.remove(&id).unwrap_or_default();
                    store.0.insert(id, own.or(attrs));
                },
            }
        }
    }

    /// Move the attributes of a node that became a `Row` to its children.
    pub(crate) fn settle_attrs(&mut self, id: NodeId) {
        if let Some(store) = &mut self.attrs
            && let Some(attrs) = store.0.remove(&id)
        {
            self.add_attrs_trusted(id, &attrs);
        }
    }

    /// Remove the typesetting attributes of a node, if they are `attrs`.
    pub(crate) fn remove_attrs(&mut self, id: NodeId, attrs: &NodeAttrs) {
        if let Some(store) = &mut self.attrs
            && store.0.get(&id) == Some(attrs)
        {
            store.0.remove(&id);
        }
        if self.attrs.as_ref().is_some_and(|store| store.0.is_empty()) {
            self.attrs = None;
        }
    }

    /// Give a node made from another one its source metadata.
    pub(crate) fn copy_provenance(&mut self, from: NodeId, to: NodeId) {
        if !self.size_overflow
            && let Some(provenance) = self.provenance.get(from)
        {
            self.provenance.insert(to, provenance);
        }
    }

    /// Attach a source byte range to a node while a reader is constructing it.
    /// Empty ranges are ignored because they do not identify authored input.
    pub(crate) fn set_source_range(&mut self, id: NodeId, span: Span) {
        if span.start < span.end {
            self.source_ranges
                .get_or_insert_with(Default::default)
                .insert(id, span);
        }
    }

    /// Return the source byte range retained for a parsed node, if any.
    #[must_use]
    pub fn source_range(&self, id: NodeId) -> Option<Span> {
        self.source_ranges.as_ref()?.get(&id).copied()
    }

    pub(crate) fn clear_source_range(&mut self, id: NodeId) {
        if let Some(ranges) = &mut self.source_ranges {
            ranges.remove(&id);
        }
    }

    /// Replace all typesetting attributes.
    pub(crate) fn set_attrs(&mut self, attrs: Vec<(NodeId, NodeAttrs)>) {
        self.attrs = (!attrs.is_empty()).then(|| Box::new(AttrStore(attrs.into_iter().collect())));
    }

    /// Remove every typesetting attribute.
    pub(crate) fn clear_attrs(&mut self) {
        self.attrs = None;
    }

    /// Give the nodes inside a wrapper about to be dropped its attributes.
    pub(crate) fn move_attrs(&mut self, from: NodeId, to: NodeId) {
        if let Some(attrs) = self.attrs(from).cloned() {
            self.add_attrs_trusted(to, &attrs);
        }
    }

    /// Return the explicit unit basis for a spacing node, if one was parsed.
    #[inline]
    pub fn space_basis(&self, id: NodeId) -> Option<SpaceBasis> {
        match self.provenance.get(id)? {
            Provenance::SpaceBasis(basis) if matches!(self.node(id), CompactNode::Space(_)) => {
                Some(basis)
            },
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn mark_array_environment(&mut self, id: NodeId, environment: MatrixKind) {
        // A refused push returns the last existing id. Its metadata belongs to
        // the original node, even while propagating the arena size error.
        if !self.size_overflow {
            self.provenance.insert(id, Provenance::Array(environment));
        }
    }

    /// Record authored row lengths and an exact finite arraystretch value for
    /// a compact rectangular array. The compact node retains the legacy
    /// percentage fallback for readers that do not carry this side metadata.
    #[inline]
    pub(crate) fn mark_table_metadata(
        &mut self,
        id: NodeId,
        row_lengths: &[usize],
        arraystretch: Option<f64>,
        num_cols: usize,
    ) {
        if self.size_overflow {
            return;
        }
        let stretch_needs_metadata = arraystretch.is_some_and(f64::is_finite);
        let CompactNode::Array { cells, .. } = *self.node(id) else {
            return;
        };
        let has_spans = self
            .children(cells)
            .iter()
            .any(|&cell| matches!(self.node(cell), CompactNode::SpannedCell { .. }));
        let rows_are_ragged = !has_spans && row_lengths.iter().any(|&length| length != num_cols);
        if !stretch_needs_metadata && !rows_are_ragged {
            return;
        }
        let row_lengths = if has_spans {
            Box::new([])
        } else {
            row_lengths
                .iter()
                .map(|&length| u16::try_from(length).unwrap_or(u16::MAX))
                .collect::<Vec<_>>()
                .into_boxed_slice()
        };
        let cell_count = self.children(cells).len() as u32;
        let metadata = TableMetadata {
            row_lengths,
            arraystretch_bits: arraystretch
                .filter(|value| value.is_finite())
                .map(f64::to_bits),
            num_cols: num_cols.min(u16::MAX as usize) as u16,
            cell_count,
            legacy_pct: match *self.node(id) {
                CompactNode::Array {
                    arraystretch_pct, ..
                } => arraystretch_pct,
                _ => unreachable!(),
            },
        };
        self.table_metadata
            .get_or_insert_with(Default::default)
            .insert(id, metadata);
    }

    #[inline]
    pub(crate) fn table_metadata(&self, id: NodeId) -> Option<&TableMetadata> {
        let metadata = self.table_metadata.as_ref()?.get(&id)?;
        let CompactNode::Array {
            cells, num_cols, ..
        } = *self.node(id)
        else {
            return None;
        };
        if metadata.num_cols != num_cols || metadata.cell_count != self.children(cells).len() as u32
        {
            return None;
        }
        Some(metadata)
    }

    /// Return the authored stretch when available, falling back to the legacy
    /// compact percentage used by trees constructed before table metadata.
    #[inline]
    pub(crate) fn arraystretch_value(&self, id: NodeId, pct: u8) -> f64 {
        self.table_metadata(id)
            .filter(|metadata| metadata.legacy_pct == pct)
            .and_then(|metadata| metadata.arraystretch_bits.map(f64::from_bits))
            .unwrap_or(f64::from(pct) / 100.0)
    }

    #[inline]
    pub(crate) fn authored_arraystretch(&self, id: NodeId) -> Option<f64> {
        self.table_metadata(id)
            .and_then(|metadata| {
                let CompactNode::Array {
                    arraystretch_pct, ..
                } = *self.node(id)
                else {
                    return None;
                };
                (metadata.legacy_pct == arraystretch_pct).then_some(metadata)
            })
            .and_then(|metadata| metadata.arraystretch_bits.map(f64::from_bits))
    }

    #[inline]
    pub(crate) fn array_environment(&self, id: NodeId) -> Option<MatrixKind> {
        match self.provenance.get(id)? {
            Provenance::Array(env) if matches!(self.node(id), CompactNode::Array { .. }) => {
                Some(env)
            },
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn mark_cases_environment(
        &mut self,
        id: NodeId,
        right: bool,
        display: bool,
        starred: bool,
    ) {
        if !self.size_overflow {
            self.provenance.insert(
                id,
                Provenance::Cases {
                    right,
                    display,
                    starred,
                },
            );
        }
    }

    #[inline]
    pub(crate) fn cases_environment(&self, id: NodeId) -> Option<(bool, bool, bool)> {
        match self.provenance.get(id)? {
            Provenance::Cases {
                right,
                display,
                starred,
            } if matches!(self.node(id), CompactNode::Array { .. }) => {
                Some((right, display, starred))
            },
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn mark_equation_array(&mut self, id: NodeId) {
        if !self.size_overflow {
            self.provenance.insert(id, Provenance::EquationArray);
        }
    }

    #[inline]
    pub(crate) fn is_equation_array(&self, id: NodeId) -> bool {
        matches!(self.provenance.get(id), Some(Provenance::EquationArray))
            && matches!(self.node(id), CompactNode::Array { .. })
    }

    #[inline]
    pub(crate) fn mark_native_array(&mut self, id: NodeId, dashes: RuleDashes) {
        if !self.size_overflow {
            self.provenance.insert(id, Provenance::NativeArray(dashes));
        }
    }

    #[inline]
    pub(crate) fn is_native_array(&self, id: NodeId) -> bool {
        matches!(self.provenance.get(id), Some(Provenance::NativeArray(_)))
            && matches!(self.node(id), CompactNode::Array { .. })
    }

    /// The dashed rules of a native array, limited to the rules it draws.
    #[inline]
    pub(crate) fn rule_dashes(&self, id: NodeId) -> RuleDashes {
        match (self.provenance.get(id), self.node(id)) {
            (
                Some(Provenance::NativeArray(dashes)),
                &CompactNode::Array {
                    col_seps, row_seps, ..
                },
            ) => RuleDashes {
                cols: dashes.cols & col_seps,
                rows: dashes.rows & row_seps,
            },
            _ => RuleDashes::default(),
        }
    }

    /// Return matrix provenance only when the current compact array still has
    /// the metadata shape that a matrix environment can represent.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn valid_matrix_environment(
        &self,
        id: NodeId,
        col_aligns: NodeSpan,
        cells: NodeSpan,
        num_cols: u16,
        arraystretch_pct: u8,
        add_jot: bool,
        array_style: bool,
        col_seps: u32,
        row_seps: u32,
    ) -> Option<(MatrixKind, super::ColumnAlign)> {
        let kind = self.array_environment(id)?;
        let expected_pitch = if kind == MatrixKind::SmallMatrix {
            50
        } else {
            100
        };
        if arraystretch_pct != expected_pitch
            || add_jot
            || array_style
            || col_seps != 0
            || row_seps != 0
        {
            return None;
        }
        let columns = self.children(col_aligns);
        let cell_count = self.children(cells).len();
        if cell_count != 0 && columns.len() != num_cols as usize {
            return None;
        }
        let mut alignment = None;
        for &column in columns {
            let CompactNode::ColAlign(value) = *self.node(column) else {
                return None;
            };
            if let Some(previous) = alignment {
                if previous != value {
                    return None;
                }
            } else {
                alignment = Some(value);
            }
        }
        Some((kind, alignment.unwrap_or(super::ColumnAlign::Center)))
    }

    #[inline]
    pub(crate) fn mark_matrix_padding(&mut self, id: NodeId) {
        if !self.size_overflow {
            self.provenance.insert(id, Provenance::MatrixPadding);
        }
    }

    #[inline]
    pub(crate) fn is_matrix_padding(&self, id: NodeId) -> bool {
        matches!(self.provenance.get(id), Some(Provenance::MatrixPadding))
            && matches!(self.node(id), CompactNode::Row(span) if span.is_empty())
    }

    /// Cap an authored span to the consecutive empty physical slots currently
    /// available after the cell. This keeps public arena edits coherent when a
    /// span is enlarged without allocating new padding or crossing content.
    pub(crate) fn effective_cell_span_in_row(
        &self,
        row: &[NodeId],
        index: usize,
        declared: u16,
    ) -> usize {
        let target = usize::from(declared.max(1)).min(row.len().saturating_sub(index));
        let mut width = 1;
        while width < target {
            let id = row[index + width];
            if !matches!(*self.node(id), CompactNode::Row(span) if span.is_empty()) {
                break;
            }
            width += 1;
        }
        width
    }

    /// Resolve the cell's alignment and the math list to typeset in it.
    pub(crate) fn table_cell_parts<'a>(
        &'a self,
        cell: &'a NodeId,
    ) -> (Option<ColumnAlign>, &'a [NodeId]) {
        let (alignment, content) = match self.node(*cell) {
            CompactNode::AlignedCell { alignment, content }
            | CompactNode::SpannedCell {
                alignment, content, ..
            } => (Some(*alignment), content),
            _ => (None, cell),
        };
        let nodes = match *self.node(*content) {
            CompactNode::Row(span) => self.children(span),
            _ => std::slice::from_ref(content),
        };
        (alignment, nodes)
    }

    /// A cell directive occupies the grid only when it is the entire cell.
    pub(crate) fn table_cell_wrapper(&self, cell: &[NodeId]) -> Option<(NodeId, usize)> {
        let &[id] = cell else {
            return None;
        };
        match *self.node(id) {
            CompactNode::AlignedCell { .. } => Some((id, 1)),
            CompactNode::SpannedCell { span, .. } => Some((id, usize::from(span.max(1)))),
            _ => None,
        }
    }

    /// Return the slice of child `NodeId`s covered by `span`.
    ///
    /// # Trust precondition
    ///
    /// This is a low-level accessor for spans that came from this arena: a
    /// reader's result, a value this arena returned, or an expression checked
    /// with [`validate_compact_depth`](crate::ast::validate_compact_depth). It
    /// does not validate the handle. An out-of-range handle panics, and an
    /// in-range one copied from another arena silently names this arena's
    /// entry. For unverified handles use [`Self::try_children`], and pass an
    /// application-built expression to the checked readers, writers and
    /// renderers, which validate it first (see
    /// [Limits and resources](https://github.com/DevExzh/mathema/blob/main/docs/limits.md#application-built-asts)).
    ///
    /// # Panics
    ///
    /// Panics if `span` ends past [`children_count`](Self::children_count).
    /// Use [`Self::try_children`] for a span that did not come from this
    /// arena.
    #[inline]
    pub fn children(&self, span: NodeSpan) -> &[NodeId] {
        let start = span.start() as usize;
        let end = start + span.len() as usize;
        &self.children[start..end]
    }

    /// Return a child span when it lies wholly within this arena.
    ///
    /// A [`NodeSpan`] is local to its arena. A span copied from another arena
    /// can still be in range here and then names this arena's child slots.
    #[inline]
    pub fn try_children(&self, span: NodeSpan) -> Option<&[NodeId]> {
        let start = span.start() as usize;
        let end = start.checked_add(span.len() as usize)?;
        self.children.get(start..end)
    }

    /// Return the interned string identified by `id`.
    ///
    /// # Trust precondition
    ///
    /// This is a low-level accessor for string handles that came from this arena: a
    /// reader's result, a value this arena returned, or an expression checked
    /// with [`validate_compact_depth`](crate::ast::validate_compact_depth). It
    /// does not validate the handle. An out-of-range handle panics, and an
    /// in-range one copied from another arena silently names this arena's
    /// entry. For unverified handles use [`Self::try_str_val`], and pass an
    /// application-built expression to the checked readers, writers and
    /// renderers, which validate it first (see
    /// [Limits and resources](https://github.com/DevExzh/mathema/blob/main/docs/limits.md#application-built-asts)).
    ///
    /// # Panics
    ///
    /// Panics if `id` is neither [`StrId::EMPTY`] nor below
    /// [`string_count`](Self::string_count). Use
    /// [`Self::try_str_val`] for a handle that did not come from this arena.
    #[inline]
    pub fn str_val(&self, id: StrId) -> &str {
        if id == StrId::EMPTY {
            return "";
        }
        let idx = id.index();
        let start = self.str_starts[idx] as usize;
        let end = self.str_starts[idx + 1] as usize;
        &self.strings[start..end]
    }

    /// Return an interned string when `id` is valid for this arena.
    ///
    /// String handles are arena-local. An in-range id copied from another
    /// arena may therefore name a different string in this arena.
    #[inline]
    pub fn try_str_val(&self, id: StrId) -> Option<&str> {
        if id == StrId::EMPTY {
            return Some("");
        }
        let idx = id.index();
        let end_idx = idx.checked_add(1)?;
        let starts = self.str_starts.get(idx..=end_idx)?;
        let start = *starts.first()? as usize;
        let end = *starts.get(1)? as usize;
        self.strings.get(start..end)
    }

    // ── Unsafe hot-path accessors (crate-internal; not part of the public API) ──
    // Kept `pub(crate)` rather than `pub`: precondition-carrying `unsafe fn`s must
    // not be part of a math library's semver-committed surface. `#[allow(dead_code)]`
    // because they are currently exercised only by the parity regression tests
    // below; they remain available as an internal fast path.

    /// # Safety
    /// `id.raw()` must be `< self.nodes.len()`.
    #[inline]
    #[allow(dead_code)]
    pub(crate) unsafe fn node_unchecked(&self, id: NodeId) -> &CompactNode {
        unsafe { self.nodes.get_unchecked(id.index()) }
    }

    /// # Safety
    /// The entire range `span.start()..span.start()+span.len()` must be
    /// within `self.children` bounds.
    #[inline]
    #[allow(dead_code)]
    pub(crate) unsafe fn children_unchecked(&self, span: NodeSpan) -> &[NodeId] {
        let start = span.start() as usize;
        let end = start + span.len() as usize;
        unsafe { self.children.get_unchecked(start..end) }
    }

    /// # Safety
    /// `id.raw()` must be `< self.str_starts.len() - 1`.
    #[inline]
    #[allow(dead_code)]
    pub(crate) unsafe fn str_unchecked(&self, id: StrId) -> &str {
        if id == StrId::EMPTY {
            return "";
        }
        unsafe {
            let idx = id.index();
            let start = *self.str_starts.get_unchecked(idx) as usize;
            let end = *self.str_starts.get_unchecked(idx + 1) as usize;
            self.strings.as_str().get_unchecked(start..end)
        }
    }

    // ── Stats ──────────────────────────────────────────────────────────

    /// Number of nodes currently stored in the arena.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Number of child references currently stored in the arena.
    #[must_use]
    pub fn children_count(&self) -> usize {
        self.children.len()
    }

    /// Number of interned strings currently stored in the arena.
    #[must_use]
    pub fn string_count(&self) -> usize {
        self.str_starts.len() - 1
    }

    /// All interned UTF-8 text in allocation order.
    pub(crate) fn string_storage(&self) -> &str {
        &self.strings
    }

    /// Total heap bytes owned by this arena (excluding the `AstArena` struct itself).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.nodes.capacity() * size_of::<CompactNode>()
            + self.provenance.heap_bytes()
            + self.source_ranges.as_ref().map_or(0, |ranges| {
                size_of::<HashMap<NodeId, Span>>() + ranges.capacity() * size_of::<(NodeId, Span)>()
            })
            + self.table_metadata.as_ref().map_or(0, |metadata| {
                size_of::<HashMap<NodeId, TableMetadata>>()
                    + metadata.capacity() * size_of::<(NodeId, TableMetadata)>()
                    + metadata
                        .values()
                        .map(|value| value.row_lengths.len() * size_of::<u16>())
                        .sum::<usize>()
            })
            + self.attrs.as_ref().map_or(0, |attrs| {
                size_of::<HashMap<NodeId, NodeAttrs>>()
                    + attrs.0.capacity() * size_of::<(NodeId, NodeAttrs)>()
            })
            + self.children.capacity() * size_of::<NodeId>()
            + self.strings.capacity()
            + self.str_starts.capacity() * size_of::<u32>()
    }
}

impl Default for AstArena {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
impl AstArena {
    /// An arena that holds at most `limit` entries.
    pub(crate) fn with_entry_limit(limit: usize) -> Self {
        Self {
            entry_limit: limit,
            ..Self::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::error::{Error, LimitKind, Span};

    fn small_arena(limit: usize) -> AstArena {
        AstArena {
            entry_limit: limit,
            ..AstArena::new()
        }
    }

    #[test]
    fn replacement_carries_source_range_provenance() {
        let mut arena = AstArena::new();
        let source = arena.push_node(CompactNode::Identifier(StrId::EMPTY));
        let destination = arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
        arena.set_source_range(source, Span::new(2, 5));
        arena.replace_from(destination, source);
        assert_eq!(arena.source_range(destination), Some(Span::new(2, 5)));
    }

    #[test]
    fn structural_mutation_clears_range_but_in_place_edit_preserves_it() {
        let mut arena = AstArena::new();
        let id = arena.push_node(CompactNode::Identifier(StrId::EMPTY));
        arena.set_source_range(id, Span::new(0, 1));
        let _ = arena.try_node_mut_in_place(id);
        assert_eq!(arena.source_range(id), Some(Span::new(0, 1)));
        let _ = arena.node_mut(id);
        assert_eq!(arena.source_range(id), None);
    }

    #[test]
    fn node_budget_allows_metadata_strings_until_an_extra_node() {
        let mut arena = AstArena::with_node_limit(Some(1));
        arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
        let metadata = arena.push_str("metadata");
        assert_eq!(arena.str_val(metadata), "metadata");
        assert!(arena.check_limits().is_ok());

        let sentinel = arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
        assert_eq!(arena.node_count(), 2);
        assert!(matches!(arena.node(sentinel), CompactNode::Row(span) if span.is_empty()));
        assert_eq!(arena.push_node(CompactNode::Number(StrId::EMPTY)), sentinel);
        assert_eq!(arena.node_count(), 2);
        assert!(matches!(
            arena.check_limits(),
            Err(Error::LimitExceeded {
                kind: LimitKind::Nodes,
                limit: 1
            })
        ));
    }

    #[test]
    fn string_growth_past_the_limit_is_refused() {
        let mut arena = small_arena(8);
        let a = arena.push_str("abcde");
        let b = arena.push_str("fghij");
        assert_eq!(arena.str_val(a), "abcde");
        assert_eq!(arena.str_val(b), "");
        assert!(matches!(
            arena.check_limits(),
            Err(Error::LimitExceeded {
                kind: LimitKind::ArenaSize,
                limit: 8
            })
        ));
    }

    #[test]
    fn boundary_strings_share_the_arena_limits_and_empty_sentinel() {
        let mut arena = small_arena(4);
        for _ in 0..8 {
            assert_eq!(arena.push_span_boundaries(&[]), StrId::EMPTY);
        }
        assert_eq!(arena.string_count(), 0);
        let id = arena.push_span_boundaries(&[SpanBoundary::Rule, SpanBoundary::SuppressGlue]);
        assert_eq!(arena.str_val(id), "|@{}");
        for _ in 0..8 {
            let empty = arena.push_str("a");
            assert_eq!(arena.str_val(empty), "");
        }
        assert_eq!(arena.string_count(), 4);
        assert!(matches!(
            arena.check_limits(),
            Err(Error::LimitExceeded {
                kind: LimitKind::ArenaSize,
                limit: 4
            })
        ));
    }

    #[test]
    fn node_growth_past_the_limit_is_refused() {
        let mut arena = small_arena(2);
        let first = arena.push_node(CompactNode::Newline);
        let second = arena.push_node(CompactNode::Newline);
        let third = arena.push_node(CompactNode::Newline);
        assert_ne!(first, second);
        assert_eq!(third, second);
        assert_eq!(arena.node_count(), 2);
        assert!(matches!(
            arena.check_limits(),
            Err(Error::LimitExceeded {
                kind: LimitKind::ArenaSize,
                ..
            })
        ));
    }

    #[test]
    fn absent_or_refused_nodes_do_not_acquire_provenance() {
        let mut arena = small_arena(1);
        assert_eq!(arena.space_basis(NodeId::NONE), None);
        let space = arena.push_space(crate::ast::Rational::new(1, 2), SpaceBasis::TextEm);
        let refused = arena.push_node(CompactNode::Newline);
        assert_eq!(refused, space);
        arena.mark_array_environment(refused, MatrixKind::Matrix);
        assert_eq!(arena.space_basis(space), Some(SpaceBasis::TextEm));
    }

    #[test]
    fn ragged_array_stride_respects_the_span_limit_before_padding() {
        let mut arena = AstArena::new();
        assert_eq!(arena.array_stride_deferred(255, 257), Some(257));
        assert!(arena.check_limits().is_ok());
        assert_eq!(arena.array_stride_deferred(256, 256), None);
        assert!(matches!(
            arena.check_limits(),
            Err(Error::LimitExceeded {
                kind: LimitKind::ListLength,
                ..
            })
        ));
        assert_eq!(arena.node_count(), 0);
    }

    #[test]
    fn provenance_store_keeps_one_entry_inline_and_overflows_safely() {
        let mut one = AstArena::new();
        let first = one.push_space(crate::ast::Rational::one(), SpaceBasis::TextEm);
        assert!(matches!(one.provenance, ProvenanceStore::Inline(_)));
        assert_eq!(one.space_basis(first), Some(SpaceBasis::TextEm));

        let second = one.push_space(crate::ast::Rational::one(), SpaceBasis::MathMu);
        assert!(matches!(one.provenance, ProvenanceStore::Overflow(_)));
        assert_eq!(one.space_basis(first), Some(SpaceBasis::TextEm));
        assert_eq!(one.space_basis(second), Some(SpaceBasis::MathMu));

        let destination = one.push_node(CompactNode::Newline);
        one.replace_from(destination, first);
        assert_eq!(one.space_basis(destination), Some(SpaceBasis::TextEm));
        one.replace_from(destination, second);
        assert_eq!(one.space_basis(destination), Some(SpaceBasis::MathMu));
        let empty = one.push_node(CompactNode::Newline);
        one.replace_from(destination, empty);
        assert_eq!(one.space_basis(destination), None);
        one.provenance.remove(first);
        assert!(matches!(one.provenance, ProvenanceStore::Inline(_)));
        one.provenance.remove(second);
        assert!(matches!(one.provenance, ProvenanceStore::Empty));
    }

    #[test]
    fn child_growth_past_the_limit_is_refused() {
        let mut arena = small_arena(3);
        let id = arena.push_node(CompactNode::Newline);
        assert!(arena.push_children(&[id, id]).is_ok());
        assert!(matches!(
            arena.push_children(&[id, id]),
            Err(Error::LimitExceeded {
                kind: LimitKind::ArenaSize,
                ..
            })
        ));
        assert!(arena.push_children_deferred(&[id, id]).is_empty());
        assert!(arena.check_limits().is_err());
    }

    use super::*;
    use crate::ast::FractionKind;
    use crate::ast::compact::CompactNode;

    #[test]
    fn push_and_retrieve_nodes() {
        let mut arena = AstArena::new();
        let s = arena.push_str("42");
        let id = arena.push_node(CompactNode::Number(s));
        assert_eq!(*arena.node(id), CompactNode::Number(s));
    }

    #[test]
    fn push_and_retrieve_strings() {
        let mut arena = AstArena::new();
        let s1 = arena.push_str("hello");
        let s2 = arena.push_str("world");
        let s3 = arena.push_str("");
        assert_eq!(arena.str_val(s1), "hello");
        assert_eq!(arena.str_val(s2), "world");
        assert_eq!(arena.str_val(s3), "");
    }

    #[test]
    fn join_last_strings_moves_the_one_before_into_the_last() {
        let mut arena = AstArena::new();
        let a = arena.push_str("ab");
        let c = arena.push_str("c");
        assert_eq!(arena.join_last_strings(c), None);
        assert_eq!(arena.join_last_strings(StrId::EMPTY), None);
        assert_eq!(arena.join_last_strings(a), Some(c));
        assert_eq!((arena.str_val(a), arena.str_val(c)), ("", "abc"));
        let d = arena.push_str("δ");
        assert_eq!(arena.join_last_strings(c), Some(d));
        assert_eq!((arena.str_val(c), arena.str_val(d)), ("", "abcδ"));
        assert_eq!(arena.string_storage(), "abcδ");
    }

    #[test]
    fn unicode_string_slices_remain_valid() {
        let mut arena = AstArena::new();
        let greek = arena.push_str("αβ");
        let math = arena.push_str("𝔸");
        assert_eq!(arena.str_val(greek), "αβ");
        assert_eq!(arena.str_val(math), "𝔸");
        // The internal fast accessor shares the same UTF-8 checked backing
        // store and must return the exact slice as the public accessor.
        unsafe {
            assert_eq!(arena.str_unchecked(greek), "αβ");
            assert_eq!(arena.str_unchecked(math), "𝔸");
        }
    }

    #[test]
    fn push_and_retrieve_children() {
        let mut arena = AstArena::new();
        let s = arena.push_str("x");
        let a = arena.push_node(CompactNode::Identifier(s));
        let s = arena.push_str("y");
        let b = arena.push_node(CompactNode::Identifier(s));
        let s = arena.push_str("z");
        let c = arena.push_node(CompactNode::Identifier(s));
        let span = arena.push_children(&[a, b, c]).unwrap();
        let kids = arena.children(span);
        assert_eq!(kids.len(), 3);
        assert_eq!(kids[0], a);
        assert_eq!(kids[1], b);
        assert_eq!(kids[2], c);
    }

    #[test]
    fn empty_children_span() {
        let arena = AstArena::new();
        let span = NodeSpan::EMPTY;
        assert_eq!(arena.children(span).len(), 0);
    }

    #[test]
    fn node_id_none_sentinel() {
        assert!(NodeId::NONE.is_none());
        assert!(!NodeId::NONE.is_some());
        let id = NodeId::new(0);
        assert!(!id.is_none());
        assert!(id.is_some());
    }

    #[test]
    fn checked_accessors_reject_invalid_handles() {
        let arena = AstArena::new();
        assert_eq!(arena.try_node(NodeId::NONE), None);
        assert_eq!(arena.try_node(NodeId::new(0)), None);
        assert_eq!(arena.try_children(NodeSpan::new(0, 1)), None);
        assert_eq!(arena.try_str_val(StrId::EMPTY), Some(""));
        assert_eq!(arena.try_str_val(StrId::new(0)), None);
    }

    #[test]
    fn checked_accessors_are_bounds_checked_but_not_arena_owners() {
        let mut foreign = AstArena::new();
        let foreign_text = foreign.push_str("foreign");
        let foreign_id = foreign.push_node(CompactNode::Identifier(foreign_text));
        let foreign_span = foreign.push_children(&[foreign_id]).unwrap();

        let mut local = AstArena::new();
        let local_text = local.push_str("local");
        let local_id = local.push_node(CompactNode::Identifier(local_text));
        let local_span = local.push_children(&[local_id]).unwrap();

        // The raw handles are equal, so an in-range handle copied from another
        // arena necessarily aliases the local entry. The checked accessors
        // provide bounds safety, not ownership tracking.
        assert_eq!(foreign_id, local_id);
        assert_eq!(foreign_span, local_span);
        assert_eq!(foreign_text, local_text);
        assert_eq!(
            local.try_node(foreign_id),
            Some(&CompactNode::Identifier(local_text))
        );
        assert_eq!(local.try_children(foreign_span), Some(&[local_id][..]));
        assert_eq!(local.try_str_val(foreign_text), Some("local"));

        let foreign_extra = foreign.push_node(CompactNode::Newline);
        assert!(local.try_node(foreign_extra).is_none());
        let foreign_long_span = foreign.push_children(&[foreign_id, foreign_extra]).unwrap();
        assert!(local.try_children(foreign_long_span).is_none());
        let foreign_extra_text = foreign.push_str("extra");
        assert!(local.try_str_val(foreign_extra_text).is_none());
    }

    #[test]
    fn checked_mutation_preserves_node_attributes() {
        let mut arena = AstArena::new();
        let before = arena.push_str("before");
        let after = arena.push_str("after");
        let id = arena.push_node(CompactNode::Identifier(before));
        let attrs = NodeAttrs::with_size(crate::ast::FontSize::Points(crate::ast::Rational::new(
            11, 1,
        )));
        arena.add_attrs(id, &attrs).unwrap();

        if let Some(CompactNode::Identifier(text)) = arena.try_node_mut_in_place(id) {
            *text = after;
        } else {
            panic!("expected an identifier");
        }

        assert_eq!(arena.try_node(id), Some(&CompactNode::Identifier(after)));
        assert_eq!(arena.attrs(id), Some(&attrs));
        assert!(arena.try_node_mut_in_place(NodeId::NONE).is_none());
        assert!(arena.try_node_mut_in_place(NodeId::new(99)).is_none());
    }

    #[test]
    fn stats() {
        let mut arena = AstArena::new();
        assert_eq!(arena.node_count(), 0);
        assert_eq!(arena.string_count(), 0);
        assert_eq!(arena.children_count(), 0);

        let s = arena.push_str("1");
        arena.push_node(CompactNode::Number(s));
        let s = arena.push_str("2");
        arena.push_node(CompactNode::Number(s));
        assert_eq!(arena.node_count(), 2);
        assert_eq!(arena.string_count(), 2);
    }

    #[test]
    fn unsafe_accessors_match_safe() {
        let mut arena = AstArena::new();
        let s = arena.push_str("test");
        let id = arena.push_node(CompactNode::Identifier(s));
        let s2 = arena.push_str("child");
        let c = arena.push_node(CompactNode::Identifier(s2));
        let span = arena.push_children(&[c]).unwrap();

        unsafe {
            assert_eq!(*arena.node_unchecked(id), *arena.node(id));
            assert_eq!(arena.children_unchecked(span), arena.children(span));
            assert_eq!(arena.str_unchecked(s), arena.str_val(s));
        }
    }

    #[test]
    fn fraction_round_trip() {
        let mut arena = AstArena::new();
        let s1 = arena.push_str("1");
        let num = arena.push_node(CompactNode::Number(s1));
        let s2 = arena.push_str("2");
        let den = arena.push_node(CompactNode::Number(s2));
        let frac = arena.push_node(CompactNode::Fraction {
            kind: FractionKind::Normal,
            num,
            den,
            thickness: None,
        });
        match *arena.node(frac) {
            CompactNode::Fraction {
                kind,
                num: n,
                den: d,
                ..
            } => {
                assert_eq!(kind, FractionKind::Normal);
                assert_eq!(
                    arena.str_val(match *arena.node(n) {
                        CompactNode::Number(s) => s,
                        _ => panic!("expected Number"),
                    }),
                    "1"
                );
                assert_eq!(
                    arena.str_val(match *arena.node(d) {
                        CompactNode::Number(s) => s,
                        _ => panic!("expected Number"),
                    }),
                    "2"
                );
            },
            _ => panic!("expected Fraction"),
        }
    }

    #[test]
    fn with_capacity_works() {
        let arena = AstArena::with_capacity(100, 50, 200);
        assert_eq!(arena.node_count(), 0);
        assert!(arena.heap_bytes() > 0);
    }
}
