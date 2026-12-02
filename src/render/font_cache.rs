//! Shared storage for lazily computed metrics, script designs and outlines.

use std::collections::HashMap;
use std::sync::{PoisonError, RwLock};

use super::fonts_registry::FontId;

const MAX_ENTRIES: usize = 4096;
const MISS_SLOTS: usize = 128;
const MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

pub(super) struct FontCache<V> {
    inner: RwLock<Entries<V>>,
}

struct Entries<V> {
    values: HashMap<u32, V>,
    // Missing glyphs compete only with other misses. A stream of arbitrary
    // Unicode characters cannot displace hot outlines or grow this table.
    misses: [u32; MISS_SLOTS],
    payload_bytes: usize,
}

impl<V: Clone> FontCache<V> {
    pub(super) fn new() -> Self {
        Self {
            inner: RwLock::new(Entries {
                values: HashMap::new(),
                misses: [0; MISS_SLOTS],
                payload_bytes: 0,
            }),
        }
    }

    pub(super) fn lookup(
        &self,
        font: FontId,
        glyph: u32,
        compute: impl FnOnce() -> Option<V>,
        payload: impl FnOnce(&V) -> usize,
    ) -> Option<V> {
        // Unicode scalars and font glyph indices both fit in 21 bits.
        let key = 1 + ((font.index() as u32) << 21 | glyph);
        let slot = (glyph as usize ^ font.index()) % MISS_SLOTS;
        {
            let entries = self.inner.read().unwrap_or_else(PoisonError::into_inner);
            if entries.misses[slot] == key {
                return None;
            }
            if let Some(hit) = entries.values.get(&key) {
                return Some(hit.clone());
            }
        }
        let value = compute();
        let mut entries = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(hit) = &value {
            let bytes = payload(hit);
            if entries.values.len() < MAX_ENTRIES - MISS_SLOTS
                && bytes <= MAX_PAYLOAD_BYTES - entries.payload_bytes
                && !entries.values.contains_key(&key)
            {
                entries.values.insert(key, hit.clone());
                entries.payload_bytes += bytes;
            }
        } else {
            entries.misses[slot] = key;
        }
        value
    }

    pub(super) fn clear(&self) {
        let mut entries = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        entries.values = HashMap::new();
        entries.misses.fill(0);
        entries.payload_bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_and_owned_path_capacity_have_independent_ceilings() {
        let cache = FontCache::new();
        let insert = |key, bytes| cache.lookup(FontId::Math, key, || Some(key), |_| bytes);
        for key in 0..MAX_ENTRIES as u32 {
            insert(key, 0);
        }
        assert_eq!(
            cache.inner.read().unwrap().values.len(),
            MAX_ENTRIES - MISS_SLOTS
        );

        cache.clear();
        insert(0, MAX_PAYLOAD_BYTES - 1);
        insert(0, 1);
        insert(1, 1);
        insert(2, 1);
        assert_eq!(cache.inner.read().unwrap().values.len(), 2);
        assert_eq!(cache.inner.read().unwrap().payload_bytes, MAX_PAYLOAD_BYTES);
        assert_eq!(cache.lookup(FontId::Math, 3, || None, |_| 0), None);
        assert_eq!(
            cache.lookup(FontId::Math, 3, || panic!("cached miss"), |_| 0),
            None
        );
        cache.clear();
        assert_eq!(insert(3, 0), Some(3));
    }
}
