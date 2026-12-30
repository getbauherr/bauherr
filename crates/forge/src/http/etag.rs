use std::collections::{HashMap, VecDeque};

const ENTRY_LIMIT: usize = 2000;
const BODY_LIMIT: usize = 1_000_000;
const TOTAL_LIMIT: usize = 32_000_000;

#[derive(Clone)]
pub(super) struct Entry {
    pub etag: String,
    pub body: String,
    pub link: Option<String>,
    size: usize,
}

/// Stored answers of conditional GETs; sizes count UTF-16 units like the TypeScript `string.length`.
#[derive(Default)]
pub(super) struct EtagCache {
    entries: HashMap<String, Entry>,
    order: VecDeque<String>,
    total: usize,
}

/// Key of one cached GET: the first 16 hex digits of the token hash, the accept header and the url.
pub(super) fn key(token: &str, accept: &str, url: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(token.as_bytes());
    let mut head = [0u8; 8];
    head.copy_from_slice(&digest[..8]);
    format!("{:016x} {accept} {url}", u64::from_be_bytes(head))
}

impl EtagCache {
    pub(super) fn get(&self, key: &str) -> Option<Entry> {
        self.entries.get(key).cloned()
    }

    fn drop_entry(&mut self, key: &str) {
        if let Some(old) = self.entries.remove(key) {
            self.total -= old.size;
            self.order.retain(|k| k != key);
        }
    }

    /// Keeps the answer unless its body is too large; a refresh moves the entry to the end, the oldest are evicted first.
    pub(super) fn store(&mut self, key: &str, etag: String, link: Option<String>, body: String) {
        let size = body.encode_utf16().count();
        if size > BODY_LIMIT {
            return;
        }
        self.drop_entry(key);
        while self.entries.len() >= ENTRY_LIMIT || self.total + size > TOTAL_LIMIT {
            let Some(oldest) = self.order.front().cloned() else {
                break;
            };
            self.drop_entry(&oldest);
        }
        self.total += size;
        self.order.push_back(key.to_owned());
        self.entries.insert(
            key.to_owned(),
            Entry {
                etag,
                body,
                link,
                size,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn total_size_evicts_the_oldest() {
        let mut cache = EtagCache::default();
        for n in 0..40 {
            cache.store(&format!("/{n}"), "e".into(), None, "x".repeat(900_000));
        }
        assert!(cache.get("/0").is_none());
        assert!(cache.get("/39").is_some());
    }

    #[test]
    fn entry_count_evicts_the_oldest_and_a_refresh_moves_to_the_end() {
        let mut cache = EtagCache::default();
        for n in 0..ENTRY_LIMIT {
            cache.store(&format!("/{n}"), "e".into(), None, "{}".into());
        }
        cache.store("/0", "e2".into(), None, "{}".into());
        cache.store("/new", "e".into(), None, "{}".into());
        assert!(cache.get("/1").is_none());
        assert_eq!(cache.get("/0").map(|e| e.etag), Some("e2".into()));
        assert_eq!(cache.entries.len(), ENTRY_LIMIT);
    }

    #[test]
    fn a_body_over_the_limit_is_not_kept() {
        let mut cache = EtagCache::default();
        cache.store("/big", "e".into(), None, "x".repeat(BODY_LIMIT + 1));
        assert!(cache.get("/big").is_none());
    }
}
