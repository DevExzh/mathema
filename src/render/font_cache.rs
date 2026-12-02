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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_and_owned_path_capacity_have_independent_ceilings() {
        let cache = FontCache::new();
        for key in 0..MAX_ENTRIES {
            cache.insert(key, key, 0);
        }
        cache.insert(MAX_ENTRIES, MAX_ENTRIES, 0);
        assert_eq!(cache.get(&(MAX_ENTRIES - 1)), Some(MAX_ENTRIES - 1));
        assert_eq!(cache.get(&MAX_ENTRIES), None);

        cache.clear();
        cache.insert(0, 1, MAX_PAYLOAD_BYTES - 1);
        cache.insert(0, 2, 1);
        cache.insert(1, 3, 1);
        cache.insert(2, 4, 1);
        assert_eq!(cache.get(&0), Some(1));
        assert_eq!(cache.get(&1), Some(3));
        assert_eq!(cache.get(&2), None);
    }
}
