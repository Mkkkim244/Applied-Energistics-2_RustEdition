//! Upstream TestPlots #7–#10: `ExternalEnergyTestPlots.java` & `CrystalResonanceGeneratorTestPlots.java`.

use ae2_e2e::mk_ae2_domain as domain;
use domain::acl::resource::{EnergyUnit, EuVoltageTier, Quantity};
use domain::acl::tick_guard::TickGuardDispatcher;
use domain::contracts::{Actionable, PowerConfig};
use domain::energy_grid::{
    CrystalResonanceGeneratorState, EnergyAcceptorState, EnergyCellState, EnergyGrid, MAE_PER_AE,
    VibrationChamberState, acl_energy_to_mae, fe_to_mae, mae_to_fe,
};
use domain::grid_graph::GridNodeId;

#[test]
fn plot07_acceptor_1ae_eq_2fe_and_eu_protection() {
    let cfg = PowerConfig::default();
    assert_eq!(fe_to_mae(200, &cfg), 100 * MAE_PER_AE);
    assert_eq!(mae_to_fe(100 * MAE_PER_AE, &cfg), 200);

    // 10 EU (LV) -> 20 AE
    let lv_mae = acl_energy_to_mae(
        Quantity::new(10),
        EnergyUnit::Eu {
            tier: EuVoltageTier::Lv,
        },
        EuVoltageTier::Lv,
        &cfg,
    )
    .unwrap();
    assert_eq!(lv_mae, 20 * MAE_PER_AE);

    // HV EU packet into LV Acceptor rejects safely (prevents silent conversion exploit)
    assert!(
        acl_energy_to_mae(
            Quantity::new(512),
            EnergyUnit::Eu {
                tier: EuVoltageTier::Hv
            },
            EuVoltageTier::Lv,
            &cfg,
        )
        .is_err()
    );

    let mut acc = EnergyAcceptorState::new(EuVoltageTier::Ev);
    let sim = acc
        .accept_external(Quantity::new(1_000), EnergyUnit::Fe, &cfg, Actionable::Simulate)
        .unwrap();
    assert_eq!(sim, 500 * MAE_PER_AE);
    assert_eq!(acc.buffer_mae, 0);

    let mod_acc = acc
        .accept_external(Quantity::new(1_000), EnergyUnit::Fe, &cfg, Actionable::Modulate)
        .unwrap();
    assert_eq!(mod_acc, 500 * MAE_PER_AE);
    assert_eq!(acc.buffer_mae, 500 * MAE_PER_AE);
}

#[test]
fn plot08_to_10_crg_vibration_cells_and_brownout_recovery() {
    let cfg = PowerConfig::default();
    let mut grid = EnergyGrid::new();
    grid.resonance_generators
        .insert(GridNodeId(1), CrystalResonanceGeneratorState::default());
    grid.resonance_generators
        .insert(GridNodeId(2), CrystalResonanceGeneratorState::default());

    // Only 1 CRG generates per grid; 2nd is suppressed per upstream rule
    let rep = grid.tick_power_group(5_000, &cfg);
    assert_eq!(rep.active_resonance_generators, 1);
    assert_eq!(rep.suppressed_resonance_generators, 1);
    assert_eq!(
        rep.generated_mae,
        CrystalResonanceGeneratorState::OUTPUT_MAE_PER_TICK
    );
    assert!(rep.powered);

    // Cells + Simulate conservation
    let mut cell = EnergyCellState::standard();
    assert_eq!(cell.capacity_mae(), 200_000 * MAE_PER_AE);
    assert_eq!(cell.inject(25_000 * MAE_PER_AE, Actionable::Simulate), 0);
    assert_eq!(cell.stored_mae, 0);
    cell.inject(25_000 * MAE_PER_AE, Actionable::Modulate);
    assert_eq!(
        cell.extract(100_000 * MAE_PER_AE, Actionable::Simulate),
        25_000 * MAE_PER_AE
    );
    assert_eq!(EnergyCellState::dense().capacity_mae(), 1_600_000 * MAE_PER_AE);
    let mut creative = EnergyCellState::creative();
    assert_eq!(creative.extract(123_456_789, Actionable::Modulate), 123_456_789);

    // Vibration Chamber scales with VirtualScale while EnergyGrid stays TickPolicy::Immune
    let mut vc = VibrationChamberState::default();
    assert!(vc.insert_fuel(400));
    let mut disp = TickGuardDispatcher::new(256);
    assert_eq!(disp.dispatch(&mut vc, 200), 1);
    assert_eq!(vc.fuel_burn_remaining, 200);
    assert!(vc.internal_buffer_mae > 0);
    assert_eq!(disp.dispatch(&mut grid, 256), 0);
    assert_eq!(disp.immune_blocks, 1);

    // Brownout triggers power_state_changed, then Acceptor restores power
    let brown = grid.tick_power_group(1_000_000, &cfg);
    assert!(!brown.powered);
    assert!(brown.power_state_changed);

    let mut acc = EnergyAcceptorState::new(EuVoltageTier::Hv);
    acc.accept_external(Quantity::new(10_000), EnergyUnit::Fe, &cfg, Actionable::Modulate)
        .unwrap();
    grid.acceptors.insert(GridNodeId(3), acc);
    let rec = grid.tick_power_group(5_000, &cfg);
    assert!(rec.powered);
    assert!(rec.power_state_changed);
}
