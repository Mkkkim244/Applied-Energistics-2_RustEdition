//! `mk-ae2-domain`: Pure-Rust domain state machines and lightweight addon SPI for
//! **Applied Energistics 2** on Horizon Nightly `9f42064` (Minecraft `26.3`), built atop
//! the standalone 0-number anti-corruption base repository `mk-acl` (`v0.1.1`).
//!
//! Zero `horizon-client` dependency: compiles and runs full domain + performance tests in < 1s.

// Single-line bridge point: when staged into `ae2.hnmod`, xtask replaces this single line
// with `pub use mk_acl::domain as acl;` so `ae2` and `mk_acl` share exact Rust type identity!
pub use mk_acl_domain as acl;

pub mod addon_spi;
pub mod autocrafting_dag;
pub mod buses_planes;
pub mod cable_bus;
pub mod channels;
pub mod classic_superset;
pub mod contracts;
pub mod crafting_cpu;
pub mod energy_grid;
pub mod grid_graph;
pub mod machines_world;
pub mod native_bridge;
pub mod p2p_qnb;
pub mod pattern_encoder;
pub mod sleep_scheduler;
pub mod spatial_io;
pub mod storage_cells;
pub mod tools_wireless;
pub mod world_state;

use acl::AclBus;
use acl::engine::Identifier;
use acl::knowledge::{KnowledgeBook, KnowledgeCategory, KnowledgeEntry, KnowledgePage};

pub const AE2_MOD_ID: &str = "ae2";
pub const AE2_VERSION: &str = "0.1.0";

const DEFAULT_AE2_ITEM_TAGS: &[(&str, &str)] = &[
    ("c:gems/certus_quartz", "ae2:certus_quartz_crystal"),
    ("c:gems/certus_quartz", "ae2:charged_certus_quartz_crystal"),
    ("c:gems/certus_quartz", "ae2:pure_certus_quartz_crystal"),
    ("c:gems/fluix", "ae2:fluix_crystal"),
    ("c:gems/fluix", "ae2:pure_fluix_crystal"),
    ("c:gems/quartz", "minecraft:quartz"),
    ("c:gems/quartz", "ae2:pure_nether_quartz_crystal"),
    ("c:silicon", "ae2:silicon"),
    ("c:dusts/certus_quartz", "ae2:certus_quartz_dust"),
    ("c:dusts/fluix", "ae2:fluix_dust"),
    ("c:dusts/sky_stone", "ae2:sky_dust"),
    ("c:dusts/ender_pearl", "ae2:ender_dust"),
    ("c:tools/wrench", "ae2:certus_quartz_wrench"),
    ("c:tools/wrench", "ae2:nether_quartz_wrench"),
    ("c:tools/wrench", "ae2:network_tool"),
    ("ae2:all_certus_quartz", "ae2:certus_quartz_crystal"),
    ("ae2:all_certus_quartz", "ae2:charged_certus_quartz_crystal"),
    ("ae2:all_certus_quartz", "ae2:pure_certus_quartz_crystal"),
    ("ae2:all_fluix", "ae2:fluix_crystal"),
    ("ae2:all_fluix", "ae2:pure_fluix_crystal"),
    ("ae2:all_nether_quartz", "minecraft:quartz"),
    ("ae2:all_nether_quartz", "ae2:pure_nether_quartz_crystal"),
    ("ae2:knife", "ae2:certus_quartz_cutting_knife"),
    ("ae2:knife", "ae2:nether_quartz_cutting_knife"),
];

const DEFAULT_AE2_BLOCK_TAGS: &[(&str, &str)] = &[
    ("ae2:growth_acceleratable", "ae2:flawless_budding_quartz"),
    ("ae2:growth_acceleratable", "ae2:flawed_budding_quartz"),
    ("ae2:growth_acceleratable", "ae2:chipped_budding_quartz"),
    ("ae2:growth_acceleratable", "ae2:damaged_budding_quartz"),
    ("ae2:growth_acceleratable", "ae2:small_quartz_bud"),
    ("ae2:growth_acceleratable", "ae2:medium_quartz_bud"),
    ("ae2:growth_acceleratable", "ae2:large_quartz_bud"),
    ("ae2:blacklisted/spatial", "minecraft:bedrock"),
    ("ae2:blacklisted/spatial", "ae2:cable_bus"),
    ("ae2:blacklisted/spatial", "ae2:spatial_io_port"),
    ("ae2:blacklisted/spatial", "ae2:spatial_pylon"),
    ("ae2:blacklisted/annihilation_plane", "minecraft:bedrock"),
];

/// Populates canonical `#c:*` and `#ae2:*` AE2 tags into an ACL [`acl::materials::TagRegistry`].
pub fn populate_default_ae2_tags(tags: &mut acl::materials::TagRegistry) {
    for &(tag, item) in DEFAULT_AE2_ITEM_TAGS {
        tags.add_item_tag(Identifier::unchecked(tag), Identifier::unchecked(item));
    }
    for &(tag, block) in DEFAULT_AE2_BLOCK_TAGS {
        tags.add_block_tag(Identifier::unchecked(tag), Identifier::unchecked(block));
    }
}

/// Builds a standalone `TagRegistry` pre-seeded with canonical AE2 tags.
pub fn build_default_ae2_tag_registry() -> acl::materials::TagRegistry {
    let mut tags = acl::materials::TagRegistry::new();
    populate_default_ae2_tags(&mut tags);
    tags
}

/// Builds the core GuideME-free `ae2:guide` knowledge book shell registered at boot.
/// Full compiled guidebook pages (`295` upstream pages) are merged at runtime from
/// `assets/ae2/knowledge/guide.json`.
pub fn build_core_ae2_guide_book() -> KnowledgeBook {
    let mut book = KnowledgeBook::new(
        Identifier::unchecked("ae2:guide"),
        "AE2 Guide",
        "Applied Energistics 2 — Matter, Energy & ME Networks",
    );
    book.add_category(KnowledgeCategory {
        id: Identifier::unchecked("ae2:getting_started"),
        title: "Getting Started".into(),
        description: "Certus Quartz, Fluix, Inscribers, and your first ME Network.".into(),
        icon: Identifier::unchecked("ae2:controller"),
        required_gate: None,
        sort_order: 0,
    });
    book.add_entry(KnowledgeEntry {
        id: Identifier::unchecked("ae2:ae2_basics"),
        category_id: Identifier::unchecked("ae2:getting_started"),
        title: "Applied Energistics 2".into(),
        icon: Identifier::unchecked("ae2:guide"),
        required_gate: None,
        sort_order: 0,
        pages: vec![KnowledgePage::Text {
            title: Some("Welcome to Applied Energistics 2".into()),
            body: "Store items and fluids as energy inside ME Drives, route up to 32 channels per Controller face, and automate recipes across mods.".into(),
        }],
    });
    book
}

/// Registers AE2's shared cross-mod contracts (`#c:*` / `#ae2:*` tags and `ae2:guide`
/// knowledge book shell) into the global `mk_acl::AclBus`.
pub fn bootstrap_into_acl_bus(bus: &mut AclBus) {
    populate_default_ae2_tags(&mut bus.tags);
    bus.knowledge.register_book(build_core_ae2_guide_book());
}
