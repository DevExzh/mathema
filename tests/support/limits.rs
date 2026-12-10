//! Which read-back errors a round trip may skip: what was written can be over
//! a size limit that what was read is not, but only when what was read was
//! already large. A small tree whose output reaches a limit has grown, which
//! is what the round trips are there to find.

use mathema::error::DEFAULT_MAX_NODES;
use mathema::{Config, Error, LimitKind};

/// The fraction of the node limit a first read must reach before a size
/// limit on reading its output back is no defect.
pub const LARGE_FRACTION: usize = 4;

/// Whether a read is large: at least a [`LARGE_FRACTION`] of the node limit
/// of `config` (of the default limit when it has none).
pub fn is_large(nodes: usize, config: &Config) -> bool {
    nodes >= config.max_nodes.unwrap_or(DEFAULT_MAX_NODES) / LARGE_FRACTION
}

/// Whether `error`, from reading back what was written from a first read of
/// `first_nodes` nodes, refuses the output only for its size: the input
/// bytes, the output bytes, the nodes or one list of the tree, after a large
/// first read ([`is_large`]). Every other error is a failure: a depth beyond
/// the limit in particular, since a written tree must nest no deeper than the
/// one read, and limits a round trip cannot reach (work, arena size).
pub fn over_size_limit(error: &Error, first_nodes: usize, config: &Config) -> bool {
    is_size_error(error) && is_large(first_nodes, config)
}

/// Whether `error` is one of the size limits of [`over_size_limit`], whatever
/// the size of the first read.
pub fn is_size_error(error: &Error) -> bool {
    match error {
        Error::InputTooLarge { .. } | Error::OutputLimit { .. } => true,
        Error::LimitExceeded { kind, .. } => matches!(
            kind,
            LimitKind::Nodes | LimitKind::ListLength | LimitKind::OutputBytes
        ),
        _ => false,
    }
}
