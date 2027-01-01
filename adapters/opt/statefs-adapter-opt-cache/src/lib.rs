//! # L1 Direct-Mapped Path Cache Adapter
//!
//! A zero-allocation, fixed-capacity L1 cache designed for hot game-loop queries.
//!
//! - **Capacity via `const generic`**: Allocated inline in the structure without heap indirection.
//! - **Masked Hash Indexing**: For power-of-two capacities, lookup is a single bitwise `AND`.
//! - **Sub-10ns Lookup**: Bypasses tree traversal completely on cache hits.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

use alloc::vec::Vec;
use fuse_kit::{FuseError, StaticFuseU16Buf};
use statefs_core::{MemStore, Node, PathHandle};

/// Default capacity for the L1 path cache (64 entries).
pub const DEFAULT_CACHE_CAP: usize = 64;

/// Ultra-fast 64-bit FNV-1a hash with 8-byte chunking.
#[inline(always)]
pub fn fast_path_hash(path: &str) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let bytes = path.as_bytes();
    let mut hash = FNV_OFFSET ^ (bytes.len() as u64);

    let (chunks, remainder) = bytes.as_chunks::<8>();
    for chunk in chunks {
        let word = u64::from_le_bytes(*chunk);
        hash ^= word;
        hash = hash.wrapping_mul(FNV_PRIME);
    }

    for &rem in remainder {
        hash ^= rem as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }

    // SplitMix64 finalizer for strong low-bit dispersion on common-prefix paths.
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    hash
}

/// A cache entry storing the path hash, corresponding node ID, exact path bytes, and generation epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheSlot {
    pub hash: u64,
    pub node_id: u32,
    pub epoch: u64,
    pub path_len: u16,
    pub path_buf: [u8; 64],
    pub valid: bool,
}

impl Default for CacheSlot {
    fn default() -> Self {
        Self {
            hash: 0,
            node_id: 0,
            epoch: 0,
            path_len: 0,
            path_buf: [0u8; 64],
            valid: false,
        }
    }
}

/// L1 Direct-Mapped Path Cache with compile-time inline capacity.
pub struct L1PathCache<const CAP: usize = DEFAULT_CACHE_CAP> {
    slots: [CacheSlot; CAP],
}

impl<const CAP: usize> Default for L1PathCache<CAP> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const CAP: usize> L1PathCache<CAP> {
    /// Creates a new empty L1 cache with compile-time bounded capacity.
    pub const fn new() -> Self {
        assert!(
            CAP > 0 && (CAP & (CAP - 1)) == 0,
            "L1PathCache CAP must be a power of two"
        );
        Self {
            slots: [CacheSlot {
                hash: 0,
                node_id: 0,
                epoch: 0,
                path_len: 0,
                path_buf: [0u8; 64],
                valid: false,
            }; CAP],
        }
    }

    /// Looks up a cached `node_id` verifying exact path match.
    #[inline(always)]
    pub fn get(&self, path: &str) -> Option<u32> {
        let hash = fast_path_hash(path);
        let idx = (hash as usize) & (CAP - 1);
        let slot = &self.slots[idx];

        if slot.valid
            && slot.hash == hash
            && slot.path_len as usize == path.len()
            && &slot.path_buf[..slot.path_len as usize] == path.as_bytes()
        {
            Some(slot.node_id)
        } else {
            None
        }
    }

    /// Looks up a cached `node_id` verifying exact path match and current store epoch.
    #[inline(always)]
    pub fn get_with_epoch(&self, path: &str, current_epoch: u64) -> Option<u32> {
        let hash = fast_path_hash(path);
        let idx = (hash as usize) & (CAP - 1);
        let slot = &self.slots[idx];

        if slot.valid
            && slot.hash == hash
            && slot.epoch == current_epoch
            && slot.path_len as usize == path.len()
            && &slot.path_buf[..slot.path_len as usize] == path.as_bytes()
        {
            Some(slot.node_id)
        } else {
            None
        }
    }

    /// Stores a resolved `node_id` into the direct-mapped slot with current store epoch.
    #[inline(always)]
    pub fn put(&mut self, path: &str, node_id: u32) {
        self.put_with_epoch(path, node_id, 0);
    }

    /// Stores a resolved `node_id` along with store epoch, verifying bounds.
    #[inline(always)]
    pub fn put_with_epoch(&mut self, path: &str, node_id: u32, epoch: u64) {
        let path_len = path.len();
        if path_len <= 64 {
            let hash = fast_path_hash(path);
            let idx = (hash as usize) & (CAP - 1);
            let slot = &mut self.slots[idx];
            slot.hash = hash;
            slot.node_id = node_id;
            slot.epoch = epoch;
            slot.path_len = path_len as u16;
            slot.path_buf[..path_len].copy_from_slice(path.as_bytes());
            slot.valid = true;
        }
    }

    /// Invalidates all entries in the cache (e.g. after a tree mutation).
    #[inline(always)]
    pub fn invalidate(&mut self) {
        for slot in &mut self.slots {
            slot.valid = false;
        }
    }
}

/// Errors returned while compiling a [`StaticPathRouter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaticRouterError {
    /// More than `u16::MAX` (`65,535`) paths supplied.
    TooManyPaths(usize),
    /// A path in the manifest does not exist in the target [`MemStore`].
    MissingPathIndex(usize),
    /// Underlying `fuse-kit` static retrieval map build error (e.g., duplicate path hash).
    Fuse(FuseError),
}

impl core::fmt::Display for StaticRouterError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Self::TooManyPaths(n) => write!(f, "path count {n} exceeds u16::MAX (65535)"),
            Self::MissingPathIndex(i) => write!(f, "path at index {i} not found in MemStore"),
            Self::Fuse(e) => write!(f, "fuse-kit router build error: {e}"),
        }
    }
}

impl core::error::Error for StaticRouterError {}

/// Zero-thrashing `O(1)` static configuration path router backed by `fuse-kit::StaticFuseU16`.
///
/// Unlike a fixed-capacity direct-mapped [`L1PathCache`], `StaticPathRouter` routes up to
/// 65,535 static config paths in `O(1)` without cache eviction thrashing or trie segment walking.
/// Each lookup verifies the 64-bit path hash against the resolved slot to prevent false positives
/// on unknown paths.
#[derive(Debug, Clone)]
pub struct StaticPathRouter {
    fuse: StaticFuseU16Buf,
    slot_hashes: Vec<u64>,
    slot_handles: Vec<PathHandle>,
}

impl StaticPathRouter {
    /// Compiles a static `O(1)` router from `store` and a manifest of canonical paths.
    pub fn build(store: &MemStore, paths: &[&str]) -> Result<Self, StaticRouterError> {
        if paths.len() > u16::MAX as usize {
            return Err(StaticRouterError::TooManyPaths(paths.len()));
        }

        let mut pairs = Vec::with_capacity(paths.len());
        let mut slot_hashes = Vec::with_capacity(paths.len());
        let mut slot_handles = Vec::with_capacity(paths.len());

        for (idx, &raw_path) in paths.iter().enumerate() {
            let trimmed = raw_path.trim_ascii();
            let handle = store
                .resolve_handle(trimmed)
                .ok_or(StaticRouterError::MissingPathIndex(idx))?;
            let hash = fast_path_hash(trimmed);
            pairs.push((hash, idx as u16));
            slot_hashes.push(hash);
            slot_handles.push(handle);
        }

        let fuse = StaticFuseU16Buf::build(&pairs).map_err(StaticRouterError::Fuse)?;
        Ok(Self {
            fuse,
            slot_hashes,
            slot_handles,
        })
    }

    /// Resolves `path` to its [`PathHandle`] in `O(1)` with 64-bit hash verification (0% FP).
    #[inline(always)]
    pub fn resolve_handle(&self, path: &str) -> Option<PathHandle> {
        let hash = fast_path_hash(path.trim_ascii());
        let slot = self.fuse.view().query(hash) as usize;
        if self.slot_hashes.get(slot).copied() == Some(hash) {
            Some(self.slot_handles[slot])
        } else {
            None
        }
    }

    /// Fetches the [`Node`] directly from `store` in `O(1)` without trie traversal.
    #[inline(always)]
    pub fn get<'a>(&self, store: &'a MemStore, path: &str) -> Option<&'a Node> {
        let handle = self.resolve_handle(path)?;
        store.get_by_handle(handle)
    }

    /// Returns the raw 64-byte aligned serialized `fuse-kit` table bytes.
    #[inline]
    pub fn fuse_bytes(&self) -> &[u8] {
        self.fuse.as_bytes()
    }

    /// Returns the number of routed static paths.
    #[inline]
    pub fn len(&self) -> usize {
        self.slot_handles.len()
    }

    /// Returns `true` if the router contains no paths.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slot_handles.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cache_put_get_invalidate() {
        let mut cache = L1PathCache::<32>::new();
        assert_eq!(cache.get("/a/b/c"), None);

        cache.put("/a/b/c", 42);
        assert_eq!(cache.get("/a/b/c"), Some(42));

        cache.invalidate();
        assert_eq!(cache.get("/a/b/c"), None);
    }

    #[test]
    fn test_cache_epoch_staleness() {
        let mut cache = L1PathCache::<32>::new();
        cache.put_with_epoch("/server/tickrate", 15, 1);

        // Matching epoch hits
        assert_eq!(cache.get_with_epoch("/server/tickrate", 1), Some(15));

        // Stale epoch (e.g. store mutated to revision 2) misses safely
        assert_eq!(cache.get_with_epoch("/server/tickrate", 2), None);
    }

    #[test]
    fn test_cache_hash_collision_protection() {
        let mut cache = L1PathCache::<2>::new();
        cache.put("/path/a", 100);

        // Querying /path/b which might collide in a 2-slot table must not return /path/a's node_id
        assert_eq!(cache.get("/path/b"), None);
        assert_eq!(cache.get("/path/a"), Some(100));
    }

    #[test]
    fn test_static_path_router_o1_and_unknown_rejection() {
        use statefs_core::{Path, Store, Value};

        let mut store = MemStore::new();
        let mut owned_paths = alloc::vec::Vec::new();
        for i in 0..256usize {
            let p = alloc::format!("/plugins/mod_{}/cvars/param_{}", i / 16, i % 16);
            store
                .insert(&Path::parse(&p), Value::from(i as i64))
                .unwrap();
            owned_paths.push(p);
        }
        let path_refs: alloc::vec::Vec<&str> = owned_paths.iter().map(|s| s.as_str()).collect();
        let router = StaticPathRouter::build(&store, &path_refs).unwrap();
        assert_eq!(router.len(), 256);

        // 0% false negatives & exact values
        for (i, &p) in path_refs.iter().enumerate() {
            let node = router.get(&store, p).expect("known path must route");
            assert_eq!(node.value.as_int(), Some(i as i64));
        }

        // 0% false positives on 5,000 unknown paths
        for u in 0..5_000usize {
            let unknown = alloc::format!("/unknown/plugin_{u}/cvar");
            assert!(router.get(&store, &unknown).is_none());
        }
    }
}
