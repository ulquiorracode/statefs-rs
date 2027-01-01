use criterion::{Criterion, Throughput, black_box, criterion_group, criterion_main};
use statefs_adapter_opt_cache::{L1PathCache, StaticPathRouter};
use statefs_core::{MemStore, Path, Store, Value};

#[inline(always)]
fn legacy_weak_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[inline(always)]
fn splitmix64_hash(bytes: &[u8]) -> u64 {
    let mut h = legacy_weak_hash(bytes);
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^= h >> 31;
    h
}

fn bench_statefs_cache_and_trim(c: &mut Criterion) {
    let paths: Vec<String> = (0..1000)
        .map(|i| format!("server/region/us-east/db/pool_{i}/max_conn"))
        .collect();

    // Verify collision distribution on 1,000 structured keys (64-slot direct-mapped cache).
    let mut legacy_slots = [0usize; 64];
    let mut splitmix_slots = [0usize; 64];
    for p in &paths {
        legacy_slots[(legacy_weak_hash(p.as_bytes()) & 63) as usize] += 1;
        splitmix_slots[(splitmix64_hash(p.as_bytes()) & 63) as usize] += 1;
    }
    let legacy_max_bucket = *legacy_slots.iter().max().unwrap();
    let splitmix_max_bucket = *splitmix_slots.iter().max().unwrap();
    println!(
        "1000-key 64-slot bucket max load: legacy={legacy_max_bucket}, splitmix64={splitmix_max_bucket}"
    );

    let mut store_group = c.benchmark_group("statefs_cache_store_64B");
    store_group.bench_function("legacy_zerofill_64B", |b| {
        let mut buf = [0u8; 64];
        b.iter(|| {
            let mut acc = 0u8;
            for p in &paths {
                let bytes = black_box(p.as_bytes());
                buf = [0u8; 64];
                let n = bytes.len().min(64);
                buf[..n].copy_from_slice(&bytes[..n]);
                acc ^= black_box(buf[0]);
            }
            black_box(acc)
        });
    });
    store_group.bench_function("optimized_inplace_write", |b| {
        let mut buf = [0u8; 64];
        b.iter(|| {
            let mut acc = 0u8;
            for p in &paths {
                let bytes = black_box(p.as_bytes());
                let n = bytes.len().min(64);
                buf[..n].copy_from_slice(&bytes[..n]);
                acc ^= black_box(buf[0]);
            }
            black_box(acc)
        });
    });
    store_group.finish();

    let ascii_inputs: Vec<&str> = vec![
        "  server/host  ",
        "\t\ncluster/node/alpha/port\r\n",
        "   auth/jwt/secret_key_name   ",
        "metrics/prometheus/enabled",
    ];
    let mut trim_group = c.benchmark_group("statefs_trim");
    trim_group.bench_function("str_trim", |b| {
        b.iter(|| {
            let mut acc = 0usize;
            for s in &ascii_inputs {
                acc += black_box(black_box(*s).trim().len());
            }
            black_box(acc)
        });
    });
    trim_group.bench_function("str_trim_ascii", |b| {
        b.iter(|| {
            let mut acc = 0usize;
            for s in &ascii_inputs {
                acc += black_box(black_box(*s).trim_ascii().len());
            }
            black_box(acc)
        });
    });
    trim_group.finish();

    // Realistic 512-key hierarchical server/plugin config tree (exceeds 64-slot L1 cache)
    const KEYS: usize = 512;
    const QUERIES: usize = 4_096;
    let mut store = MemStore::new();
    let namespaces = [
        "/server/net",
        "/plugins/moderation/cvars",
        "/physics/world",
        "/audio/mixer",
    ];
    let mut config_paths = Vec::with_capacity(KEYS);
    for i in 0..KEYS {
        let p = format!(
            "{}/group_{}/setting_{}",
            namespaces[i % namespaces.len()],
            (i / 4) % 16,
            i
        );
        store
            .insert(&Path::parse(&p), Value::from(i as i64))
            .unwrap();
        config_paths.push(p);
    }
    let path_refs: Vec<&str> = config_paths.iter().map(|s| s.as_str()).collect();
    let router = StaticPathRouter::build(&store, &path_refs).expect("build StaticPathRouter");

    // Non-sequential query workload across all 512 active keys
    let mut queries = Vec::with_capacity(QUERIES);
    let mut state = 0x55AA_1234usize;
    for _ in 0..QUERIES {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        queries.push(path_refs[state % KEYS]);
    }

    // Verify exact parity before timing
    for &q in &queries {
        assert_eq!(
            router.get(&store, q).unwrap().value.as_int(),
            store.get_str(q).unwrap().value.as_int()
        );
    }
    eprintln!(
        "\n[statefs-rs 512-key StaticPathRouter] fuse table = {} B ({:.2} B/path)",
        router.fuse_bytes().len(),
        router.fuse_bytes().len() as f64 / KEYS as f64
    );

    let mut route_group = c.benchmark_group("statefs_512key_routing_4096q");
    route_group.throughput(Throughput::Elements(QUERIES as u64));

    route_group.bench_function("memstore_trie_get_str", |b| {
        b.iter(|| {
            let mut sum = 0i64;
            for &q in black_box(&queries) {
                if let Some(n) = store.get_str(q) {
                    sum += n.value.as_int().unwrap_or(0);
                }
            }
            black_box(sum)
        })
    });

    route_group.bench_function("l1_cache64_with_trie_fallback", |b| {
        let mut l1 = L1PathCache::<64>::new();
        b.iter(|| {
            let mut sum = 0i64;
            for &q in black_box(&queries) {
                let node = if let Some(id) = l1.get(q) {
                    store.get_by_handle(statefs_core::PathHandle(id))
                } else if let Some(h) = store.resolve_handle(q) {
                    l1.put(q, h.0);
                    store.get_by_handle(h)
                } else {
                    None
                };
                if let Some(n) = node {
                    sum += n.value.as_int().unwrap_or(0);
                }
            }
            black_box(sum)
        })
    });

    route_group.bench_function("fuse_kit_static_path_router", |b| {
        b.iter(|| {
            let mut sum = 0i64;
            for &q in black_box(&queries) {
                if let Some(n) = router.get(&store, q) {
                    sum += n.value.as_int().unwrap_or(0);
                }
            }
            black_box(sum)
        })
    });

    route_group.finish();
}

criterion_group!(benches, bench_statefs_cache_and_trim);
criterion_main!(benches);
