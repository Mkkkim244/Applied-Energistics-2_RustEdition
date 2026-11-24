//! Tier 4: Cross-Mod `mk_acl` Integration (Botania Corporea / Altars + Astral Time Dilation +
//! Curios Accessories), Dedicated-Server Restart Persistence, & Real 4-Mod Co-Load Verification.

use ae2_e2e::mk_ae2_domain as domain;
use ae2_e2e::{ae2_out_dir, astral_out_dir, botania_out_dir, validate_four_mod_coload};
use domain::acl::accessories::{AccessoryInventory, AccessorySlotKind};
use domain::acl::automation::{
    AutomationError, InMemoryIndexedStorage, IndexedStoragePort, PatternBatch, PatternCraftState,
    PatternCraftable, PatternOutput,
};
use domain::acl::engine::{BlockPos, DimensionId, Identifier, PlayerId, Vec3};
use domain::acl::resource::{Quantity, ResourceKey};
use domain::acl::tick_guard::{Acceleratable, TickGuardDispatcher, TickPolicy};
use domain::buses_planes::{BusFilterConfig, StorageBusState, VisitedNetworkGuard};
use domain::contracts::{
    AEColor, AccessRestriction, Actionable, ChannelMode, Facing, PowerConfig, RedstoneSignalState,
    StorageFilter,
};
use domain::crafting_cpu::{LockCraftingMode, PatternProviderState};
use domain::grid_graph::{GridFlags, GridId, GridNodeId, GridNodeKind};
use domain::machines_world::InscriberState;
use domain::pattern_encoder::{EncodedPattern, PatternId, PatternSlotSpec};
use domain::storage_cells::{
    AeKey, BasicStorageCellState, CellChannelKind, CellSlot, CellTier, MeDriveState,
    MeStorageNetwork,
};
use domain::tools_wireless::{WirelessAccessPointState, WirelessTerminalKind, WirelessTerminalState};
use domain::world_state::Ae2UniverseState;

#[derive(Default)]
struct MockAstralBotaniaAltar {
    batch: Option<PatternBatch>,
    done: Option<(u64, Vec<PatternOutput>, Vec<PatternOutput>)>,
}

impl PatternCraftable for MockAstralBotaniaAltar {
    fn can_accept(&self, _: &PatternBatch) -> bool {
        self.batch.is_none() && self.done.is_none()
    }

    fn inject_batch(&mut self, batch: PatternBatch) -> Result<(), AutomationError> {
        if !self.can_accept(&batch) {
            return Err(AutomationError::MachineBusy);
        }
        self.batch = Some(batch);
        Ok(())
    }

    fn poll_state(&self) -> PatternCraftState {
        if let Some((batch_id, outputs, returned_catalysts)) = &self.done {
            PatternCraftState::Completed {
                batch_id: *batch_id,
                outputs: outputs.clone(),
                returned_catalysts: returned_catalysts.clone(),
            }
        } else if let Some(b) = &self.batch {
            PatternCraftState::Crafting {
                batch_id: b.batch_id,
                progress_bps: 5_000,
            }
        } else {
            PatternCraftState::Idle
        }
    }

    fn collect_outputs(&mut self) -> Option<(Vec<PatternOutput>, Vec<PatternOutput>)> {
        self.done.take().map(|(_, o, c)| (o, c))
    }
}

impl MockAstralBotaniaAltar {
    fn complete_crafting(&mut self) {
        if let Some(b) = self.batch.take() {
            let catalysts = b
                .inputs
                .iter()
                .filter(|i| i.catalyst)
                .map(|i| PatternOutput {
                    key: i.key.clone(),
                    amount: i.amount,
                })
                .collect();
            let outputs = vec![PatternOutput {
                key: ResourceKey::item("botania:terrasteel_ingot"),
                amount: Quantity::new(1),
            }];
            self.done = Some((b.batch_id, outputs, catalysts));
        }
    }
}

#[test]
fn cross_mod_botania_astral_accessories_and_tick_guard() {
    // 1. StorageBus <-> Botania Corporea IndexedStoragePort
    let mut corporea = InMemoryIndexedStorage::unbounded();
    corporea.insert_key(ResourceKey::item("botania:livingrock"), Quantity::new(128), false);
    let sbus = StorageBusState {
        priority: 5,
        access: AccessRestriction::ReadWrite,
        storage_filter: StorageFilter::ExtractableOnly,
        config: BusFilterConfig::default(),
        target_grid: Some(GridId(42)),
    };
    let mut guard = VisitedNetworkGuard::standard();
    assert_eq!(
        sbus.extract_through_bus(
            &mut corporea,
            &AeKey::item("botania:livingrock"),
            64,
            Actionable::Modulate,
            &mut guard,
        ),
        64
    );

    // 2. PatternProvider <-> PatternCraftable altar with zero-drop catalyst preservation
    let pat = EncodedPattern::encode_processing(
        PatternId(1),
        Identifier::unchecked("botania:terrasteel"),
        vec![
            PatternSlotSpec::exact(AeKey::item("botania:manasteel_ingot"), 1),
            PatternSlotSpec::catalyst(AeKey::item("astralsorcery:celestial_crystal"), 1),
        ],
        vec![(AeKey::item("botania:terrasteel_ingot"), 1)],
    )
    .unwrap();
    let mut prov = PatternProviderState::new(GridNodeId(1));
    prov.lock_mode = LockCraftingMode::LockUntilAllReturned;
    let mut altar = MockAstralBotaniaAltar::default();
    prov.dispatch_to_craftable(&pat, &mut altar, RedstoneSignalState::default())
        .unwrap();
    altar.complete_crafting();
    let (outs, cats) = altar.collect_outputs().unwrap();
    assert_eq!(outs[0].key, ResourceKey::item("botania:terrasteel_ingot"));
    assert_eq!(cats[0].key, ResourceKey::item("astralsorcery:celestial_crystal"));
    prov.on_item_returned(&AeKey::item("botania:terrasteel_ingot"), 1);
    prov.on_item_returned(&AeKey::item("astralsorcery:celestial_crystal"), 1);
    assert!(!prov.locked);

    // 3. Wireless Terminal equipped in mk_acl Curio accessory slot
    let player = PlayerId::from_u128(0xFEED);
    let dim = DimensionId::overworld();
    let mut inv = AccessoryInventory::default_for_player(player);
    let mut wap = WirelessAccessPointState::new(GridNodeId(2), GridId(1), dim.clone(), BlockPos::ZERO);
    wap.booster_cards = 8;
    let mut wterm = WirelessTerminalState::new(WirelessTerminalKind::WirelessCraftingTerminal);
    wterm.linked_grid = Some(GridId(1));
    let slot = wterm.equip_into_acl_accessories(&mut inv, None).unwrap();
    assert_eq!(inv.slots[slot].kind, AccessorySlotKind::Curio);
    assert!(
        wterm
            .try_open_remote(
                &wap,
                true,
                player,
                &dim,
                Vec3::new(16.0, 64.0, 0.0),
                &PowerConfig::default(),
            )
            .is_ok()
    );

    // 4. Astral Horologium time acceleration obeys TickGuardDispatcher cleanly
    let mut ins = InscriberState::default();
    assert_eq!(ins.tick_policy(), TickPolicy::VirtualScale { max_scale: 256 });
    let mut disp = TickGuardDispatcher::new(256);
    assert_eq!(disp.dispatch(&mut ins, 128), 1);
}

#[test]
fn server_restart_persistence_preserves_cells_cables_and_config() {
    let mut uni = Ae2UniverseState::new();
    let ow = DimensionId::overworld();
    let mut drive = MeDriveState::new(10);
    let mut cell = BasicStorageCellState::new(CellTier::Tier16k, CellChannelKind::Item);
    cell.insert(AeKey::item("ae2:fluix_crystal"), 1_024, Actionable::Modulate);
    drive.slots[0] = Some(CellSlot::Basic(cell));

    {
        let ds = uni.dim_mut(&ow);
        ds.register_machine_node(
            &ow,
            BlockPos::ZERO,
            GridNodeKind::Controller,
            GridFlags::DENSE_CAPACITY,
            0,
            ChannelMode::Default,
        );
        let mut cb = domain::cable_bus::CableBusState::new();
        cb.set_core_cable(domain::cable_bus::CoreCableState::new(
            domain::cable_bus::CableType::Smart,
            AEColor::Blue,
        ))
        .unwrap();
        cb.attach_part(
            Facing::Up,
            domain::cable_bus::CablePartKind::P2pTunnel {
                tunnel_type: Identifier::unchecked("ae2:me_p2p_tunnel"),
                frequency: 4096,
                is_input: true,
            },
        )
        .unwrap();
        ds.place_or_update_cable_bus(&ow, BlockPos::new(1, 64, 0), cb, ChannelMode::Default);
        ds.drives.insert(BlockPos::new(2, 64, 0), drive);
    }

    let serialized = uni.to_json_pretty().unwrap();
    let restored = Ae2UniverseState::from_json_str(&serialized).unwrap();
    let r_ow = restored.dim(&ow).unwrap();
    assert_eq!(r_ow.drives.len(), 1);
    assert!(r_ow.cable_buses.contains_key(&BlockPos::new(1, 64, 0)));

    let mut net = MeStorageNetwork::new();
    net.drives.insert(GridNodeId(1), r_ow.drives[&BlockPos::new(2, 64, 0)].clone());
    assert_eq!(
        net.count_key(&ResourceKey::item("ae2:fluix_crystal")),
        Quantity::new(1_024)
    );
}

#[test]
fn real_four_mod_coload_mk_acl_ae2_botania_astral_passes() {
    let report = validate_four_mod_coload(&ae2_out_dir(), &botania_out_dir(), &astral_out_dir())
        .expect("4-mod Horizon bundle co-load validation must pass cleanly");
    assert_eq!(
        report.mod_ids,
        vec![
            "ae2".to_owned(),
            "astralsorcery".to_owned(),
            "botania".to_owned(),
            "mk_acl".to_owned(),
        ]
    );
    assert_eq!(report.asset_collision_count, 0);
    assert_eq!(report.horizon_data_collision_count, 0);
    assert_eq!(report.injection_non_astral, 0);
}
