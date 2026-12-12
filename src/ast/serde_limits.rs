//! Resource accounting while serde constructs a recursive heap expression.
//! Derived enum/Box/Vec deserializers call back into MathNode's Deserialize
//! implementation. Each callback shares the enclosing document's budget.

use std::cell::Cell;
use std::fmt;
use std::marker::PhantomData;

use serde::de::{Deserialize, DeserializeSeed, Deserializer, Error, SeqAccess, Visitor};

use super::{DisplayStyle, ExprMeta, MathExpr, MathNode};
use crate::Config;

#[derive(Clone, Copy)]
struct Budget {
    depth: usize,
    max_depth: usize,
    nodes_left: usize,
    bytes_left: usize,
}

thread_local! {
    static ACTIVE: Cell<Option<Budget>> = const { Cell::new(None) };
}

// Restore the enclosing document even if a caller's deserializer unwinds.
struct Document(Option<Budget>);
impl Drop for Document {
    fn drop(&mut self) {
        ACTIVE.set(self.0);
    }
}

fn enter_document(config: &Config) -> Document {
    let budget = Budget {
        depth: 0,
        max_depth: config.effective_max_depth(),
        nodes_left: config.max_nodes.unwrap_or(usize::MAX),
        bytes_left: config.max_input_bytes.unwrap_or(usize::MAX),
    };
    Document(ACTIVE.replace(Some(budget)))
}

fn enter_default_if_needed() -> Option<Document> {
    ACTIVE
        .get()
        .is_none()
        .then(|| enter_document(&Config::default()))
}

impl Config {
    /// Deserialize an AST, a node or a document containing them. The byte
    /// check covers the entire encoded slice, including whitespace and escape
    /// sequences, before the supplied format decoder runs. Recursive serde
    /// callbacks share the configured node, depth and decoded payload budgets.
    ///
    /// Bare `Deserialize` uses [`Config::default`] for each top-level AST.
    /// For example, two sibling expressions in a user struct get separate
    /// budgets. Use this method to share one budget across the entire document,
    /// customize the limits or check the encoded length. A format may also
    /// enforce its own recursion or input limits.
    ///
    /// ```
    /// let bytes = br#"{"display":"Inline","nodes":[{"Identifier":"x"}]}"#;
    /// let expr: mathema::MathExpr = mathema::Config::default()
    ///     .deserialize_ast_slice(bytes, serde_json::from_slice).unwrap();
    /// assert_eq!(expr.nodes.len(), 1);
    /// ```
    pub fn deserialize_ast_slice<'de, T, E: Error>(
        &self,
        bytes: &'de [u8],
        decode: impl FnOnce(&'de [u8]) -> Result<T, E>,
    ) -> Result<T, E> {
        self.check_input_len(bytes.len()).map_err(E::custom)?;
        let _document = enter_document(self);
        decode(bytes)
    }
}

impl<'de> Deserialize<'de> for MathExpr {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(remote = "MathExpr", rename = "MathExpr")]
        struct Wire {
            #[serde(deserialize_with = "sequence")]
            nodes: Vec<MathNode>,
            display: DisplayStyle,
            #[serde(default)]
            meta: ExprMeta,
        }
        let _document = enter_default_if_needed();
        Wire::deserialize(d)
    }
}

struct NodeDepth;
impl Drop for NodeDepth {
    fn drop(&mut self) {
        let mut budget = ACTIVE.get().unwrap();
        budget.depth -= 1;
        ACTIVE.set(Some(budget));
    }
}

pub(super) fn node<E: Error>(read: impl FnOnce() -> Result<MathNode, E>) -> Result<MathNode, E> {
    let _document = enter_default_if_needed();
    let mut budget = ACTIVE.get().unwrap();
    if budget.depth > budget.max_depth {
        return Err(E::custom(
            "AST nesting depth limit exceeded (Config::with_max_depth)",
        ));
    }
    budget.nodes_left = budget
        .nodes_left
        .checked_sub(1)
        .ok_or_else(|| E::custom("AST node count limit exceeded (Config::with_max_nodes)"))?;
    budget.depth += 1;
    ACTIVE.set(Some(budget));
    let _level = NodeDepth;
    let node = read()?;
    if budget.depth == 1 {
        // Include logical table dimensions and implicit command groups.
        super::check_node_depth(&node, 0, budget.max_depth).map_err(E::custom)?;
    }
    Ok(node)
}

fn charge_bytes<E: Error>(bytes: usize) -> Result<(), E> {
    if let Some(mut budget) = ACTIVE.get() {
        budget.bytes_left = budget.bytes_left.checked_sub(bytes).ok_or_else(|| {
            E::custom("AST decoded byte limit exceeded (Config::with_max_input_bytes)")
        })?;
        ACTIVE.set(Some(budget));
    } else if bytes > crate::error::DEFAULT_MAX_INPUT_BYTES {
        return Err(E::custom(
            "AST decoded byte limit exceeded (Config::with_max_input_bytes)",
        ));
    }
    Ok(())
}

struct Text;
impl<'de> Visitor<'de> for Text {
    type Value = String;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a string")
    }
    fn visit_str<E: Error>(self, value: &str) -> Result<String, E> {
        charge_bytes(value.len())?;
        Ok(value.to_owned())
    }
    fn visit_string<E: Error>(self, value: String) -> Result<String, E> {
        charge_bytes(value.len())?;
        Ok(value)
    }
}

pub(super) fn string<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    d.deserialize_string(Text)
}

pub(super) fn optional_string<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(transparent)]
    struct Bounded(#[serde(deserialize_with = "string")] String);
    Option::<Bounded>::deserialize(d).map(|value| value.map(|s| s.0))
}

// A format's sequence size hint can be arbitrarily large. Allocate only for
// elements actually delivered, including empty matrix cells and row vectors.
#[derive(Clone, Copy)]
struct List<S>(S);

impl<'de, S: Copy + DeserializeSeed<'de>> DeserializeSeed<'de> for List<S> {
    type Value = Vec<S::Value>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_seq(self)
    }
}

impl<'de, S: Copy + DeserializeSeed<'de>> Visitor<'de> for List<S> {
    type Value = Vec<S::Value>;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a sequence")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element_seed(self.0)? {
            charge_bytes(1)?;
            values.push(value);
        }
        Ok(values)
    }
}

pub(super) fn sequence<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    List(PhantomData::<T>).deserialize(d)
}

pub(super) fn groups<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Vec<MathNode>>, D::Error> {
    List(List(PhantomData)).deserialize(d)
}

pub(super) fn rows<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Vec<Vec<MathNode>>>, D::Error> {
    List(List(List(PhantomData))).deserialize(d)
}

// Unlike a decoder, a serializer already has the whole tree. Reject a deep
// root before entering the recursive format implementation. Keep a depth
// guard active even if a custom serializer re-enters with an unrelated tree.
pub(super) fn serialize_node<S: serde::Serializer>(
    node: &MathNode,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    thread_local! {
        static LEVEL: Cell<usize> = const { Cell::new(0) };
    }
    struct Level(usize);
    impl Drop for Level {
        fn drop(&mut self) {
            LEVEL.set(self.0);
        }
    }
    let depth = LEVEL.get();
    if depth == 0 {
        super::check_node_depth(node, 0, super::MAX_AST_DEPTH)
            .map_err(serde::ser::Error::custom)?;
    } else if depth > super::MAX_AST_DEPTH {
        return Err(serde::ser::Error::custom(
            "AST nesting depth limit exceeded",
        ));
    }
    let _level = Level(LEVEL.replace(depth + 1));
    super::WireNode::serialize(node, serializer)
}
