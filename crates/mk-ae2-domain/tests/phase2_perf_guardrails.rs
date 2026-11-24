use std::time::Instant;

use mk_ae2_domain::storage_cells::{AeKey, KeyCounter};

#[test]
fn bench_10000_key_storage_lookup_insert_extract_budget() {
    let mut counter = KeyCounter::new();
    let keys: Vec<AeKey> = (0..10_000u32)
        .map(|i| AeKey::item(format!("ae2:bench_item_{i:05}")))
        .collect();

    for (i, k) in keys.iter().enumerate() {
        counter.add(k.clone(), ((i as u128) + 1) * 1_000_000_000_000);
    }
    assert_eq!(counter.len(), 10_000);

    let ops = 100_000usize;
    let mut acc = 0u128;
    let start = Instant::now();
    for step in 0..ops {
        let key = &keys[(step * 97) % keys.len()];
        match step % 3 {
            0 => {
                acc ^= counter.get(key);
            }
            1 => {
                counter.add(key.clone(), 16);
            }
            _ => {
                acc ^= counter.remove(key, 8);
            }
        }
    }
    let elapsed_us = start.elapsed().as_secs_f64() * 1_000_000.0;
    let mean_us_per_op = elapsed_us / ops as f64;
    println!(
        "[Phase2 Benchmark] 10,000-key KeyCounter mixed get/add/remove: {mean_us_per_op:.3} us/op (checksum={acc})"
    );

    #[cfg(not(debug_assertions))]
    assert!(
        mean_us_per_op < 5.0,
        "release guardrail failed: 10,000-key KeyCounter took {mean_us_per_op:.3} us/op (budget < 5.0 us)"
    );
}
