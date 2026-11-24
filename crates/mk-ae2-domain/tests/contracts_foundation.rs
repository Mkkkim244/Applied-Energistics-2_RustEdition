use mk_ae2_domain::acl::AclBus;
use mk_ae2_domain::acl::engine::{
    BlockPos, BlockStateSnapshot, ContainerOps, DimensionId, Identifier, ItemStack, PlayerId, Vec3,
    WorldAccess,
};
use mk_ae2_domain::contracts::{
    AEColor, AccessRestriction, Actionable, Ae2Effect, Ae2ServerConfig, Ae2WorldQuery, ChannelMode,
    CrystalGrowthMode, DeterministicRng, Facing, MockAe2World, PowerUnits, RedstoneMode,
    RedstoneSignalState,
};
use mk_ae2_domain::{AE2_MOD_ID, bootstrap_into_acl_bus};

#[test]
fn ae_color_table_matches_upstream_parity_matrix() {
    assert_eq!(AEColor::ALL.len(), 17);
    assert_eq!(AEColor::DYES.len(), 16);
    assert_eq!(AEColor::Transparent.slug(), "fluix");

    let expected: &[(AEColor, &str, u32, u32, u32, u32)] = &[
        (AEColor::White, "white", 0xB4B4B4, 0xE0E0E0, 0xF9F9F9, 0x000000),
        (AEColor::LightGray, "light_gray", 0x7E7E7E, 0xA09FA0, 0xC4C4C4, 0x000000),
        (AEColor::Gray, "gray", 0x4F4F4F, 0x6C6B6C, 0x949294, 0x000000),
        (AEColor::Black, "black", 0x131313, 0x272727, 0x3B3B3B, 0xFFFFFF),
        (AEColor::Lime, "lime", 0x4EC04E, 0x70E259, 0xB3F86D, 0x000000),
        (AEColor::Yellow, "yellow", 0xFFCF40, 0xFFE359, 0xF4FF80, 0x000000),
        (AEColor::Orange, "orange", 0xD9782F, 0xECA23C, 0xF2BA49, 0x000000),
        (AEColor::Brown, "brown", 0x6E4A12, 0x7E5C16, 0x8E6E1A, 0x000000),
        (AEColor::Red, "red", 0xAA212B, 0xD73E42, 0xF07665, 0x000000),
        (AEColor::Pink, "pink", 0xD86EAA, 0xFF99BB, 0xFBCAD5, 0x000000),
        (AEColor::Magenta, "magenta", 0xC15189, 0xD5719C, 0xE69EBF, 0x000000),
        (AEColor::Purple, "purple", 0x6E5CB8, 0x915DCD, 0xB06FDD, 0x000000),
        (AEColor::Blue, "blue", 0x337FF0, 0x3894FF, 0x40C1FF, 0x000000),
        (AEColor::LightBlue, "light_blue", 0x69B9FF, 0x70D2FF, 0x80F7FF, 0x000000),
        (AEColor::Cyan, "cyan", 0x22B0AE, 0x2FCCB7, 0x65E8C9, 0x000000),
        (AEColor::Green, "green", 0x079B6B, 0x17B86D, 0x32D850, 0x000000),
        (AEColor::Transparent, "fluix", 0x5A479E, 0x915DCD, 0xE2A3E3, 0x000000),
    ];

    for &(color, slug, dark, med, bright, contrast) in expected {
        assert_eq!(color.slug(), slug);
        assert_eq!(color.black_variant(), dark, "{color:?} black_variant");
        assert_eq!(color.medium_variant(), med, "{color:?} medium_variant");
        assert_eq!(color.white_variant(), bright, "{color:?} white_variant");
        assert_eq!(color.contrast_text_color(), contrast, "{color:?} contrast");
    }

    assert!(AEColor::Transparent.matches(AEColor::Blue));
    assert!(AEColor::Blue.matches(AEColor::Transparent));
    assert!(AEColor::Red.matches(AEColor::Red));
    assert!(!AEColor::Red.matches(AEColor::Blue));
}

#[test]
fn facing_algebra_and_channel_modes() {
    for (idx, &f) in Facing::ALL.iter().enumerate() {
        assert_eq!(f.bit_index() as usize, idx);
        assert_eq!(Facing::from_bit_index(idx as u8), Some(f));
        assert_eq!(f.opposite().opposite(), f);
        let p = BlockPos::new(10, 64, -5);
        assert_eq!(f.opposite().offset_pos(f.offset_pos(p)), p);
    }
    assert_eq!(Facing::from_bit_index(6), None);

    assert_eq!(ChannelMode::Default.ad_hoc_limit(), Some(8));
    assert_eq!(ChannelMode::Default.cable_limit(), Some(8));
    assert_eq!(ChannelMode::Default.dense_cable_limit(), Some(32));
    assert_eq!(ChannelMode::X2.dense_cable_limit(), Some(64));
    assert_eq!(ChannelMode::X4.dense_cable_limit(), Some(128));
    assert_eq!(ChannelMode::Infinite.dense_cable_limit(), None);
}

#[test]
fn server_config_toml_roundtrip_and_defaults() {
    let cfg = Ae2ServerConfig::default();
    assert_eq!(cfg.channels.channel_mode, ChannelMode::Default);
    assert_eq!(cfg.world.crystals.crystal_growth_mode, CrystalGrowthMode::Hybrid);
    assert!(cfg.classic_superset.enable_classic_grindstone);
    assert!(cfg.classic_superset.enable_classic_security_station);
    assert_eq!(cfg.power.ae_per_fe_numerator, 1);
    assert_eq!(cfg.power.ae_per_fe_denominator, 2);
    assert_eq!(cfg.spatial.vault_band_origin_x, 16_000_000);
    assert_eq!(cfg.spatial.vault_band_origin_z, 16_000_000);

    let toml_text = cfg.to_toml_string().expect("serialize default config");
    let parsed = Ae2ServerConfig::from_toml_str(&toml_text).expect("parse serialized config");
    assert_eq!(cfg, parsed);

    let custom = r#"
[channels]
channel_mode = "x4"

[world.crystals]
crystal_growth_mode = "classic_seeds"

[classic_superset]
enable_classic_grindstone = false
enable_classic_security_station = true
"#;
    let parsed_custom = Ae2ServerConfig::from_toml_str(custom).expect("parse custom config");
    assert_eq!(parsed_custom.channels.channel_mode, ChannelMode::X4);
    assert_eq!(
        parsed_custom.world.crystals.crystal_growth_mode,
        CrystalGrowthMode::ClassicSeeds
    );
    assert!(!parsed_custom.classic_superset.enable_classic_grindstone);
    assert!(parsed_custom.classic_superset.enable_classic_security_station);
    assert_eq!(parsed_custom.spatial.vault_band_origin_x, 16_000_000);
}

#[test]
fn rng_power_units_mock_world_and_acl_bootstrap() {
    let mut r1 = DeterministicRng::new(0xAE2_26_3);
    let mut r2 = DeterministicRng::new(0xAE2_26_3);
    for _ in 0..10 {
        assert_eq!(r1.next_u64(), r2.next_u64());
    }

    assert_eq!(PowerUnits::Ae.convert(100, PowerUnits::Fe), 200);
    assert_eq!(PowerUnits::Fe.convert(200, PowerUnits::Ae), 100);
    assert_eq!(PowerUnits::Eu.convert(50, PowerUnits::Ae), 100);
    assert_eq!(PowerUnits::Ae.convert(100, PowerUnits::Eu), 50);

    assert!(RedstoneMode::HighSignal.is_active(RedstoneSignalState {
        power: 1,
        rising_edge: false,
    }));
    assert!(!RedstoneMode::LowSignal.is_active(RedstoneSignalState {
        power: 1,
        rising_edge: false,
    }));
    assert!(AccessRestriction::ReadWrite.allows_read());
    assert!(AccessRestriction::ReadWrite.allows_write());
    assert!(!AccessRestriction::Read.allows_write());

    let mut world = MockAe2World::new();
    let dim = DimensionId::overworld();
    let pos = BlockPos::new(0, 64, 0);
    let north = Facing::North.offset_pos(pos);
    world.host.set_block(&dim, north, BlockStateSnapshot::simple("minecraft:chest"));
    world.host.create_container(dim.clone(), north, 27);
    world
        .host
        .set_slot(&dim, north, 0, Some(ItemStack::single("ae2:certus_quartz_crystal")));
    world.set_fluid_tank(
        dim.clone(),
        Facing::East.offset_pos(pos),
        Some(Identifier::unchecked("minecraft:water")),
        4000,
        16000,
    );

    let inv = world.adjacent_inventory(&dim, pos, Facing::North).unwrap();
    assert_eq!(inv.slots.len(), 27);
    assert_eq!(
        inv.slots[0].as_ref().unwrap().item_id.as_str(),
        "ae2:certus_quartz_crystal"
    );
    let tank = world.adjacent_fluid(&dim, pos, Facing::East).unwrap();
    assert_eq!(tank.amount_mb, 4000);

    let eff = Ae2Effect::SpawnParticle {
        dim,
        pos: Vec3::new(0.5, 64.5, 0.5),
        particle_id: Identifier::unchecked("ae2:energy"),
        color_rgb: AEColor::Transparent.medium_variant(),
        count: 4,
    };
    assert!(matches!(eff, Ae2Effect::SpawnParticle { .. }));
    let _ = (Actionable::Simulate, PlayerId::from_u128(1));

    let mut bus = AclBus::new();
    bootstrap_into_acl_bus(&mut bus);
    assert_eq!(AE2_MOD_ID, "ae2");
    assert!(bus.tags.item_has_tag(
        &Identifier::unchecked("ae2:certus_quartz_crystal"),
        &Identifier::unchecked("c:gems/certus_quartz")
    ));
    assert!(bus.tags.block_has_tag(
        &Identifier::unchecked("ae2:flawless_budding_quartz"),
        &Identifier::unchecked("ae2:growth_acceleratable")
    ));
    assert!(bus.knowledge.book(&Identifier::unchecked("ae2:guide")).is_some());
}
