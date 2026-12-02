//! Shared storage for lazily computed metrics and outlines.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{PoisonError, RwLock};

const MAX_ENTRIES: usize = 4096;
const MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

pub(super) struct FontCache<K, V> {
    inner: RwLock<Entries<K, V>>,
}

struct Entries<K, V> {
    values: HashMap<K, V>,
    payload_bytes: usize,
}

impl<K: Eq + Hash, V: Clone> FontCache<K, V> {
    pub(super) fn new() -> Self {
        Self {
            inner: RwLock::new(Entries {
                values: HashMap::new(),
                payload_bytes: 0,
            }),
        }
    }

    pub(super) fn get(&self, key: &K) -> Option<V> {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .values
            .get(key)
            .cloned()
    }

    /// Keep hot entries across requests. New entries that do not fit are
    /// still usable by the current render.
    pub(super) fn insert(&self, key: K, value: V, heap_bytes: usize) {
        let mut entries = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        if entries.values.len() < MAX_ENTRIES
            && heap_bytes <= MAX_PAYLOAD_BYTES - entries.payload_bytes
            && !entries.values.contains_key(&key)
        {
            entries.values.insert(key, value);
            entries.payload_bytes += heap_bytes;
        }
    }

    pub(super) fn clear(&self) {
        let mut entries = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        entries.values = HashMap::new();
        entries.payload_bytes = 0;
    }
}
