use std::time::Instant;

use mk_ae2_domain::acl::engine::Identifier;
use mk_ae2_domain::autocrafting_dag::{PatternIndex, calculate_crafting_plan_with_index};
use mk_ae2_domain::pattern_encoder::{EncodedPattern, PatternId, PatternSlotSpec};
use mk_ae2_domain::storage_cells::{AeKey, KeyCounter};

#[test]
fn bench_50_depth_autocrafting_dag_budget() {
    // Construct a 50-layer deep crafting chain with partial stock and branching ingredients
    // backed by a 1,000-key ME network inventory snapshot.
    let mut stock = KeyCounter::new();
    for i in 0..1_000u32 {
        stock.add(AeKey::item(format!("ae2:mat_{i:04}")), 100_000);
    }

    let mut patterns = Vec::new();
    for level in 1..=51u64 {
        let out = AeKey::item(format!("ae2:tier_{level:02}"));
        let prev = if level == 1 {
            AeKey::item("ae2:mat_0001")
        } else {
            AeKey::item(format!("ae2:tier_{:02}", level - 1))
        };
        let extra = AeKey::item(format!("ae2:mat_{:04}", (level * 7) % 1_000));
        patterns.push(
            EncodedPattern::encode_processing(
                PatternId(level),
                Identifier::unchecked(format!("ae2:craft_tier_{level:02}")),
                vec![
                    PatternSlotSpec::exact(prev, 1),
                    PatternSlotSpec::exact(extra, 2),
                ],
                vec![(out, 1)],
            )
            .unwrap(),
        );
    }

    let target = AeKey::item("ae2:tier_51");
    let index = PatternIndex::build(&patterns);

    let warm = calculate_crafting_plan_with_index(&target, 4, &stock, &patterns, &index);
    assert!(!warm.simulated);
    assert_eq!(warm.steps.len(), 51);
    assert_eq!(warm.max_depth_reached, 50);

    let iters = 500usize;
    let start = Instant::now();
    let mut total_bytes = 0u64;
    for _ in 0..iters {
        let plan = calculate_crafting_plan_with_index(&target, 4, &stock, &patterns, &index);
        total_bytes ^= plan.bytes_required;
    }
    let elapsed_us = start.elapsed().as_secs_f64() * 1_000_000.0;
    let mean_us = elapsed_us / iters as f64;
    println!(
        "[Phase4 Benchmark] 50-depth autocrafting DAG solve: {mean_us:.2} us/simulation (bytes={})",
        warm.bytes_required ^ (total_bytes & 0)
    );

    #[cfg(not(debug_assertions))]
    assert!(
        mean_us < 200.0,
        "release guardrail failed: 50-depth autocrafting simulation took {mean_us:.2} us (budget < 200.0 us)"
    );
}
