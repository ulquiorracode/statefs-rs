use criterion::{Criterion, black_box, criterion_group, criterion_main};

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
}

criterion_group!(benches, bench_statefs_cache_and_trim);
criterion_main!(benches);
