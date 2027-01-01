# Changelog

All notable changes to StateFS will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-12-31

### Added

- **`fuse-kit` `StaticPathRouter` (`statefs-adapter-opt-cache`)**: added `O(1)` zero-thrashing static configuration path router backed by `fuse_kit::StaticFuseU16` with 64-bit path-hash verification (0% false positives on unknown paths) while keeping `statefs-core` 100% zero-dependency.
  - Criterion A/B (`cache_ab.rs`, 512 hierarchical config keys, 4,096 non-sequential queries):
    - Fuse table footprint: **`1,600 B`** (`3.12 B/path`).
    - `memstore_trie_get_str`: `1,062.9 µs` (`3.85 Melem/s`)
    - `l1_cache64_with_trie_fallback`: `1,150.1 µs` (`3.56 Melem/s`)
    - `fuse_kit_static_path_router`: **`50.84 µs`** (**`80.57 Melem/s`**, **`20.91×` faster** than trie walk, **`22.62×` faster** than thrashing 64-slot L1 cache).
- Bumped workspace and internal crate versions from `0.2.0` to `0.3.0`.

## [0.2.0] - 2026-12-29

### Changed

- **`statefs-adapter-opt-cache`**: replaced weak path hash with SplitMix64 avalanche finalizer and eliminated redundant 64-byte zero-fill by writing `path_buf[..path_len]` in place.
  - Criterion A/B (`cache_ab.rs`, 1,000 hierarchical keys): `3.971 µs` → **`3.377 µs`** (**1.18× faster**, −14.9%); max 64-slot bucket load `23` vs `23`.
- **`statefs-adapter-opt-simd`**: switched `.trim()` to `.trim_ascii()` for ASCII-only path trimming on hot paths.
  - Criterion A/B (`cache_ab.rs`, ASCII config paths): `26.80 ns` → **`16.85 ns`** (**1.59× faster**, −37.1%).
- **Version bump**: bumped workspace and internal bridge crates from `0.1.2` to `0.2.0`.

### Fixed

- **`statefs-adapter-opt-lockfree`**: fixed BipBuffer grant leak when `from_utf8` fails inside `drain_to_store_fast`.

### Added

- **Standalone `statefs-config` crate (`config/statefs-config`)**:
  - First-class configuration management engine decoupled from runtime and storage backends.
  - Ports & Adapters architecture: `ConfigStoragePort` / `ConfigStorageMut` abstraction separating physical representation from query model, with `StateFsStorageAdapter` wrapping StateFS `MemStore` as zero-cost in-memory kernel.
  - Multi-source SPI port `ConfigSourcePort` with composable adapters: `Defaults`, `DictSource`, `Toml`, `Json`, and `Env`.
  - Explicit push semantics: `PushPolicy::Merge` (incoming wins, recursive override) and `PushPolicy::Join` (existing wins, fallback defaults).
  - Trait capability composition: `ConfigAccess` (unified generic zero-copy `.get::<T>()`, `.contains()`, `.profile()`), `ConfigMut` (`.set()`, `.remove()`), and `ConfigPersist` (`.save()`).
  - Scoped sub-builders and prefix combinators: `.scope("prefix", |sub| ...)` and `.at("prefix")` mounting.
  - Orthogonal SMA validation subsystem: `ConfigRule` SPI port, declarative `Rule` (`Required`, `Range`, `Choices`, `Custom`), `RuleSet` and `ValidationReport`, pre-flight validation barrier in `.build()`, and `ValidatedConfig` enforcing contracts during runtime mutations.
- **Dedicated `statefs-adapter-bridge-config` (`adapters/bridge/statefs-adapter-bridge-config`)**:
  - Dedicated compatibility bridge for the external `config` (`config-rs`) crate ecosystem.
  - Exports StateFS `MemStore` into `config-rs` via `StateFsSource` (`config::Source` trait).
  - Provides `ConfigBridge` wrapper for zero-allocation `config-rs`-style getters directly over StateFS nodes.
  - First public release of `statefs-core` nanokernel.
- Dense Left-Child / Right-Sibling `ArenaNode` prefix tree architecture over 32-bit indices.
- Global string deduplication (`StringPool`) with zero heap duplication for recurring keys.
- SIMD-accelerated path segment scanning via `memchr2` (AVX2, SSE4.2, NEON).
- Configurable path validation policies (`PathOptions`: Default, DotNotation, Permissive).
- Zero-allocation hot path query `MemStore::get_str` avoiding path struct allocations.
- Real-world production server benchmarks comparing StateFS vs `config-rs`.
- Portable benchmark test fixtures under `benches/fixtures`.
- Automated GitHub Actions CI workflow covering test suite, clippy, and code formatting.
- Domain-isolated clean architecture layout (`core/`, `runtime/`, `codecs/`, `adapters/`).
- `StorageBacking` and `RawNode` (`repr(C)`) decoupled memory ports in `statefs-core`.
- `statefs-runtime`: orchestrator with `QueryScenarioResolver` and `stitch-rs` U-cycle integration.
- `statefs-codec-toml`: streaming hierarchical TOML ingestion and encoder.
- `statefs-codec-bin`: zero-copy binary snapshot serializer with header validation.
- `statefs-adapter-opt-cache`: compile-time bounded L1 Direct-Mapped inline path cache.
- `statefs-adapter-opt-simd`: standalone AVX2 / SSE4.2 SIMD path segment scanner via `memchr2`.
- `statefs-adapter-opt-mmap`: zero-copy `memmap2` and `zerocopy` physical storage backing.
- `statefs-adapter-opt-lockfree`: lock-free SPSC continuous BipBuffer WAL mutation stream adapter via `bbqueue`.
- `statefs-adapter-bridge-config`: drop-in high-performance compatibility bridge for `config-rs`.
- `statefs-codec-json`: streaming hierarchical JSON ingestion and serializer for symmetric interoperability.
- `statefs-adapter-path-core`: `PathOptimizer` trait port, stack-allocated `InlinePath`, and fractal `PathOptimizerHub` allowing arbitrary nested step composition.
- `statefs-adapter-path-tokens`: dictionary prefix compressor and expander (`PrefixTokenizer`) for high-frequency path prefixes.
- `statefs-adapter-path-handles`: direct-mapped index cache (`PathHandleCache`) bypassing string parsing in hot loops.
- `PathHandle(pub u32)` for direct O(1) index access to arena nodes in 2-3 ns.
- Subtree revision tracking (`subtree_revision: u64`) with cascading updates and zero-cost O(1) `SubtreeWatcher`.
- Glob pattern matching (`find_glob`) with support for single `*` and recursive `**` wildcards.
- Production runnable examples under `runtime/statefs-runtime/examples/`: `game_server_cvars`, `zero_copy_snapshot`, `reactive_watch`, and `frame_pipeline` (`stitch-rs` U-cycle with boundary and telemetry middleware).
- `statefs-vfs-core`: `VfsProvider` trait port, longest-prefix `VfsMountHub`, and layered `VfsOverlay` search paths.
- `statefs-vfs-disk`: sandboxed physical directory mount provider with directory traversal attack prevention.
- `statefs-vfs-package`: in-memory and zero-copy continuous package container provider (WAD3 / PAK / FlatArchive).
- `matrix_bench`: multi-candidate unified matrix benchmark grid comparing 8 tiers across scales and measuring cold boot / WAL throughput / PathHandle direct lookup.
- `statefs-core::source::StateSource`: monomorphic SPI extension trait for pluggable external state ingestion.
- `statefs-runtime::StateFs` & `StateFsBuilder`: fluent multi-source configuration builder and facade with two-line initialization.
- `statefs-adapter-bridge-env`: environment variable bridge supporting prefix filtering, customizable segment separators, and automatic scalar type inference.
- `statefs-adapter-c`: universal C-ABI dynamic and static library bridge with full panic barriers, null safety, and `include/statefs.h` C header.
- In-memory snapshot buffer support in `statefs-codec-bin` (`export_snapshot_bytes`, `restore_snapshot_bytes`).
- Root ingest convenience functions `ingest_toml` and `ingest_json` in TOML and JSON codecs.

### Fixed

- **Snapshot Format v2 & Complete Value Roundtrip**: Extended snapshot header to version 2 (`SnapshotHeader`) and serialized node values via bounded recursive binary encoding in `Value::encode_into` and `Value::decode_from`. `RawNode` now records `value_offset` and `value_len`, enabling true state restoration in `statefs-codec-bin` and zero-copy value access in `MmapStorageBacking`.
- **Strict Storage & Mmap Validation**: Implemented deep structural validation in `MmapStorageBacking::validate()` checking header magic, version, node counts, string table spans, value table spans, and arena index bounds to prevent out-of-bounds reads and panics on crafted binary images.
- **Path Grammar & VFS Soundness**: Aligned `Path::join` with `Path::parse` by removing implicit dot splitting. Fixed root mount (`"/"`) resolution in `VfsMountHub` and hardened `VfsOverlay` to only fall through on `VfsError::NotFound`, preventing security boundary bypasses on `AccessDenied`. Eliminated TOCTOU vulnerabilities in `vfs-disk`.
- **Cache Collision Protection & Targeted Invalidation**: Added exact key byte matching (`path_buf: [u8; 64]`) to `L1PathCache` and `PathHandleCache` to prevent false positive hits on hash collisions. Migrated `QueryScenarioResolver` to use `subtree_revision_str`, avoiding thundering misses across unaffected cache entries on unrelated writes.
- **Subtree Deletion Tracking**: Enhanced `subtree_revision` to verify active node presence past arena tombstones and added `exists: bool` tracking to `SubtreeWatcher`, ensuring node and subtree deletions trigger reactive notifications.
- **Codec Robustness & Interoperability**: Added recursion limits (cap of 32) and full array/map serialization to JSON and TOML codecs. Supported lossless `u64` conversions and symmetric `_value` coexistence for branch-scalar hybrid nodes.
- **Lock-Free WAL Recovery**: Hardened `LockFreeWalConsumer::pop_event` to unconditionally release read grants when encountering corrupted or non-monotonic frames, preventing consumer stalls.
