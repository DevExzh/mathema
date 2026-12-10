//! Which errors are a size limit: the round-trip checks of the fuzz targets
//! and of the tests read back what was written, and what was written can be
//! larger than what was read. Such a read is refused, not wrong.

use mathema::{Error, LimitKind};

/// Whether `error` refuses an input only for its size: the input bytes, the
/// output bytes, the nodes, the arena or one list of the tree, or the work of
/// a request. Every other error is a failure: a depth beyond the limit in
/// particular, since a written tree must nest no deeper than the one read.
pub fn over_size_limit(error: &Error) -> bool {
    match error {
        Error::InputTooLarge { .. } | Error::OutputLimit { .. } => true,
        Error::LimitExceeded { kind, .. } => matches!(
            kind,
            LimitKind::Nodes
                | LimitKind::ArenaSize
                | LimitKind::ListLength
                | LimitKind::OutputBytes
                | LimitKind::Work
        ),
        _ => false,
    }
}
