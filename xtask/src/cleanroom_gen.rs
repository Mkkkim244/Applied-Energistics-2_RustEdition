//! Mode B (`cleanroom`): Pure-Rust zero-network AE2 Horizon `9f42064` Content API `0.2` generator
//! and procedural texture/animation/structure/recipe fallback synthesizer.
//!
//! Also provides the authoritative `data/ae2/horizon/**` declarations (`102` upstream blocks +
//! `2` classic `rv6` blocks, `262` upstream standalone items + `7` classic items, `2` entities,
//! `38` menus, `2` creative tabs) reused by `upstream_sync`.

use crate::horizon_schema::{
    BlockDecl, BlockProperties, BlockShapes, CreativeTabDecl, EntityTypeDecl, ItemDecl,
    MenuCrafting, MenuTypeDecl, Rarity, RenderShape, StateLight, StateProperty,
    mc26_3_block_self_drop_loot_table, mc26_3_shaped_recipe, mc26_3_shapeless_recipe,
};
use crate::package::{encode_png_rgba, write_and_pack_hmod};
use mk_acl_domain::engine::Identifier;
use mk_acl_domain::multiblock::{BlockMatcher, StructureBlueprint};
use mk_acl_domain::nbt::encode_blueprint_to_structure_nbt;
use mk_ae2_domain::contracts::AEColor;
use mk_ae2_domain::{AE2_MOD_ID, AE2_VERSION};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct BuildReport {
    pub ae2_hmod: PathBuf,
    pub ae2_entry_count: usize,
}

/// All 102 upstream `e7103cec` blocks (plus 2 classic `rv6` blocks in `CLASSIC_BLOCKS`).
pub const UPSTREAM_BLOCKS: &[&str] = &[
    "16k_crafting_storage",
    "1k_crafting_storage",
    "256k_crafting_storage",
    "4k_crafting_storage",
    "64k_crafting_storage",
    "cable_bus",
    "cell_workbench",
    "charger",
    "chipped_budding_quartz",
    "chiseled_quartz_block",
    "chiseled_quartz_slab",
    "chiseled_quartz_stairs",
    "chiseled_quartz_wall",
    "condenser",
    "controller",
    "crafting_accelerator",
    "crafting_monitor",
    "crafting_unit",
    "crank",
    "creative_energy_cell",
    "crystal_resonance_generator",
    "cut_quartz_block",
    "cut_quartz_slab",
    "cut_quartz_stairs",
    "cut_quartz_wall",
    "damaged_budding_quartz",
    "debug_cube_gen",
    "debug_energy_gen",
    "debug_item_gen",
    "debug_phantom_node",
    "dense_energy_cell",
    "drive",
    "energy_acceptor",
    "energy_cell",
    "flawed_budding_quartz",
    "flawless_budding_quartz",
    "fluix_block",
    "fluix_slab",
    "fluix_stairs",
    "fluix_wall",
    "growth_accelerator",
    "inscriber",
    "interface",
    "io_port",
    "large_quartz_bud",
    "light_detector",
    "matrix_frame",
    "me_chest",
    "medium_quartz_bud",
    "molecular_assembler",
    "mysterious_cube",
    "not_so_mysterious_cube",
    "paint",
    "pattern_provider",
    "quantum_link",
    "quantum_ring",
    "quartz_block",
    "quartz_brick_slab",
    "quartz_brick_stairs",
    "quartz_brick_wall",
    "quartz_bricks",
    "quartz_cluster",
    "quartz_fixture",
    "quartz_glass",
    "quartz_pillar",
    "quartz_pillar_slab",
    "quartz_pillar_stairs",
    "quartz_pillar_wall",
    "quartz_slab",
    "quartz_stairs",
    "quartz_vibrant_glass",
    "quartz_wall",
    "sky_stone_block",
    "sky_stone_brick",
    "sky_stone_brick_slab",
    "sky_stone_brick_stairs",
    "sky_stone_brick_wall",
    "sky_stone_chest",
    "sky_stone_slab",
    "sky_stone_small_brick",
    "sky_stone_small_brick_slab",
    "sky_stone_small_brick_stairs",
    "sky_stone_small_brick_wall",
    "sky_stone_stairs",
    "sky_stone_tank",
    "sky_stone_wall",
    "small_quartz_bud",
    "smooth_quartz_block",
    "smooth_quartz_slab",
    "smooth_quartz_stairs",
    "smooth_quartz_wall",
    "smooth_sky_stone_block",
    "smooth_sky_stone_chest",
    "smooth_sky_stone_slab",
    "smooth_sky_stone_stairs",
    "smooth_sky_stone_wall",
    "spatial_anchor",
    "spatial_io_port",
    "spatial_pylon",
    "tiny_tnt",
    "vibration_chamber",
    "wireless_access_point",
];

pub const CLASSIC_BLOCKS: &[&str] = &["grindstone", "security_station"];

pub const NON_CABLE_STANDALONE_ITEMS: &[&str] = &[
    "advanced_card",
    "annihilation_core",
    "annihilation_plane",
    "basic_card",
    "blank_pattern",
    "cable_anchor",
    "cable_energy_acceptor",
    "cable_interface",
    "cable_pattern_provider",
    "calculation_processor",
    "calculation_processor_press",
    "capacity_card",
    "cell_component_16k",
    "cell_component_1k",
    "cell_component_256k",
    "cell_component_4k",
    "cell_component_64k",
    "certus_quartz_axe",
    "certus_quartz_crystal",
    "certus_quartz_cutting_knife",
    "certus_quartz_dust",
    "certus_quartz_hoe",
    "certus_quartz_pickaxe",
    "certus_quartz_shovel",
    "certus_quartz_sword",
    "certus_quartz_wrench",
    "charged_certus_quartz_crystal",
    "charged_staff",
    "color_applicator",
    "conversion_monitor",
    "crafting_card",
    "crafting_pattern",
    "crafting_terminal",
    "creative_storage_cell",
    "dark_monitor",
    "debug_card",
    "debug_eraser",
    "debug_meteorite_placer",
    "debug_replicator_card",
    "ender_dust",
    "energy_card",
    "energy_level_emitter",
    "engineering_processor",
    "engineering_processor_press",
    "entropy_manipulator",
    "equal_distribution_card",
    "export_bus",
    "facade",
    "fe_p2p_tunnel",
    "fluid_cell_housing",
    "fluid_p2p_tunnel",
    "fluid_storage_cell_16k",
    "fluid_storage_cell_1k",
    "fluid_storage_cell_256k",
    "fluid_storage_cell_4k",
    "fluid_storage_cell_64k",
    "fluix_axe",
    "fluix_crystal",
    "fluix_dust",
    "fluix_hoe",
    "fluix_pearl",
    "fluix_pickaxe",
    "fluix_shovel",
    "fluix_sword",
    "fluix_upgrade_smithing_template",
    "formation_core",
    "formation_plane",
    "fuzzy_card",
    "guide",
    "import_bus",
    "inverted_toggle_bus",
    "inverter_card",
    "item_cell_housing",
    "item_p2p_tunnel",
    "item_storage_cell_16k",
    "item_storage_cell_1k",
    "item_storage_cell_256k",
    "item_storage_cell_4k",
    "item_storage_cell_64k",
    "level_emitter",
    "light_p2p_tunnel",
    "logic_processor",
    "logic_processor_press",
    "matter_ball",
    "matter_cannon",
    "me_p2p_tunnel",
    "memory_card",
    "meteorite_compass",
    "missing_content",
    "monitor",
    "name_press",
    "nether_quartz_axe",
    "nether_quartz_cutting_knife",
    "nether_quartz_hoe",
    "nether_quartz_pickaxe",
    "nether_quartz_shovel",
    "nether_quartz_sword",
    "nether_quartz_wrench",
    "network_tool",
    "pattern_access_terminal",
    "pattern_encoding_terminal",
    "portable_fluid_cell_16k",
    "portable_fluid_cell_1k",
    "portable_fluid_cell_256k",
    "portable_fluid_cell_4k",
    "portable_fluid_cell_64k",
    "portable_item_cell_16k",
    "portable_item_cell_1k",
    "portable_item_cell_256k",
    "portable_item_cell_4k",
    "portable_item_cell_64k",
    "printed_calculation_processor",
    "printed_engineering_processor",
    "printed_logic_processor",
    "printed_silicon",
    "processing_pattern",
    "quantum_entangled_singularity",
    "quartz_fiber",
    "redstone_card",
    "redstone_p2p_tunnel",
    "semi_dark_monitor",
    "silicon",
    "silicon_press",
    "singularity",
    "sky_dust",
    "smithing_table_pattern",
    "spatial_cell_component_128",
    "spatial_cell_component_16",
    "spatial_cell_component_2",
    "spatial_storage_cell_128",
    "spatial_storage_cell_16",
    "spatial_storage_cell_2",
    "speed_card",
    "stonecutting_pattern",
    "storage_bus",
    "storage_monitor",
    "terminal",
    "toggle_bus",
    "view_cell",
    "void_card",
    "wireless_booster",
    "wireless_crafting_terminal",
    "wireless_receiver",
    "wireless_terminal",
    "wrapped_generic_stack",
];

pub const CLASSIC_ITEMS: &[&str] = &[
    "pure_certus_quartz_crystal",
    "pure_nether_quartz_crystal",
    "pure_fluix_crystal",
    "certus_crystal_seed",
    "nether_crystal_seed",
    "fluix_crystal_seed",
    "biometric_card",
];

const CABLE_FAMILIES: &[&str] = &[
    "glass_cable",
    "covered_cable",
    "smart_cable",
    "covered_dense_cable",
    "smart_dense_cable",
];

/// Returns all 262 upstream standalone items + 7 classic `rv6` items.
pub fn all_standalone_item_ids() -> Vec<String> {
    let mut out: Vec<String> = NON_CABLE_STANDALONE_ITEMS
        .iter()
        .chain(CLASSIC_ITEMS.iter())
        .map(|s| (*s).to_string())
        .collect();
    for color in AEColor::ALL {
        let slug = color.slug();
        for family in CABLE_FAMILIES {
            out.push(format!("{slug}_{family}"));
        }
        if color != AEColor::Transparent {
            out.push(format!("{slug}_paint_ball"));
            out.push(format!("{slug}_lumen_paint_ball"));
        }
    }
    out.sort();
    out.dedup();
    out
}

pub fn build_cleanroom_to(workspace_root: &Path, out_dir: &Path) -> Result<BuildReport, String> {
    let mut files = build_base_horizon_scaffold()?;
    populate_cleanroom_assets_and_data(&mut files)?;

    let out_zip = out_dir.join("ae2.hmod");
    let content_dir = workspace_root.join("target/horizon-cleanroom-staged");
    let count = write_and_pack_hmod(AE2_MOD_ID, &files, Some(&content_dir), &out_zip)?;
    Ok(BuildReport {
        ae2_hmod: out_zip,
        ae2_entry_count: count,
    })
}

pub fn build_cleanroom(workspace_root: &Path) -> Result<BuildReport, String> {
    build_cleanroom_to(workspace_root, &workspace_root.join("target/horizon-cleanroom"))
}

/// Builds the complete Horizon `9f42064` API `0.2` declarations (`horizon-mod.toml`,
/// `data/ae2/horizon/{block,item,entity_type,menu,creative_tab}/*.json`) shared by both
/// `cleanroom` and `upstream-sync`.
pub fn build_base_horizon_scaffold() -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    files.insert("horizon-mod.toml".into(), render_hmod_manifest().into_bytes());

    let mut obtainable_items: BTreeSet<String> = BTreeSet::new();

    for &name in UPSTREAM_BLOCKS.iter().chain(CLASSIC_BLOCKS.iter()) {
        let decl = build_block_decl(name);
        if decl.item {
            obtainable_items.insert(format!("ae2:{name}"));
        }
        files.insert(
            format!("data/ae2/horizon/block/{name}.json"),
            serde_json::to_vec_pretty(&decl).map_err(|e| e.to_string())?,
        );
    }

    for name in all_standalone_item_ids() {
        let decl = build_item_decl(&name);
        obtainable_items.insert(format!("ae2:{name}"));
        files.insert(
            format!("data/ae2/horizon/item/{name}.json"),
            serde_json::to_vec_pretty(&decl).map_err(|e| e.to_string())?,
        );
    }

    // Entities: Tiny TNT Primed (thrown/entity) + Fluix Researcher Villager
    let tiny_tnt_ent = EntityTypeDecl::thrown("ae2:tiny_tnt", 0.0);
    files.insert(
        "data/ae2/horizon/entity_type/tiny_tnt_primed.json".into(),
        serde_json::to_vec_pretty(&tiny_tnt_ent).map_err(|e| e.to_string())?,
    );
    let mut researcher_attrs = BTreeMap::new();
    researcher_attrs.insert("minecraft:max_health".to_string(), 20.0);
    researcher_attrs.insert("minecraft:movement_speed".to_string(), 0.5);
    let researcher_ent = EntityTypeDecl::living("minecraft:wandering_trader", researcher_attrs);
    files.insert(
        "data/ae2/horizon/entity_type/fluix_researcher.json".into(),
        serde_json::to_vec_pretty(&researcher_ent).map_err(|e| e.to_string())?,
    );

    // Menus (all <= 256 slots)
    for (slug, decl) in build_ae2_menus() {
        files.insert(
            format!("data/ae2/horizon/menu/{slug}.json"),
            serde_json::to_vec_pretty(&decl).map_err(|e| e.to_string())?,
        );
    }

    // Creative tabs: main (authentic MainCreativeTab ordering, excluding debug/internal/encoded items) + facades
    let main_items = order_main_creative_tab_items(&obtainable_items);
    let main_tab = CreativeTabDecl {
        title: "itemGroup.ae2.main".into(),
        icon: "ae2:controller".into(),
        items: main_items,
    };
    files.insert(
        "data/ae2/horizon/creative_tab/main.json".into(),
        serde_json::to_vec_pretty(&main_tab).map_err(|e| e.to_string())?,
    );

    let facades_tab = CreativeTabDecl {
        title: "itemGroup.ae2.facades".into(),
        icon: "ae2:facade".into(),
        items: vec!["ae2:facade".into()],
    };
    files.insert(
        "data/ae2/horizon/creative_tab/facades.json".into(),
        serde_json::to_vec_pretty(&facades_tab).map_err(|e| e.to_string())?,
    );

    Ok(files)
}

fn order_main_creative_tab_items(obtainable_items: &BTreeSet<String>) -> Vec<String> {
    let excluded = |id: &str| {
        let stem = id.strip_prefix("ae2:").unwrap_or(id);
        matches!(
            stem,
            "facade"
                | "missing_content"
                | "wrapped_generic_stack"
                | "matrix_frame"
                | "paint"
                | "crafting_pattern"
                | "processing_pattern"
                | "smithing_table_pattern"
                | "stonecutting_pattern"
                | "debug_card"
                | "debug_cube_gen"
                | "debug_energy_gen"
                | "debug_eraser"
                | "debug_item_gen"
                | "debug_meteorite_placer"
                | "debug_phantom_node"
                | "debug_replicator_card"
        )
    };

    let available: BTreeSet<&str> = obtainable_items
        .iter()
        .map(String::as_str)
        .filter(|id| !excluded(id))
        .collect();

    let mut ordered: Vec<String> = Vec::with_capacity(available.len());
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    let mut seen_dyn: BTreeSet<String> = BTreeSet::new();

    let mut push_stem = |stem: &str| {
        let full = format!("ae2:{stem}");
        if let Some(&existing) = available.get(full.as_str())
            && seen_dyn.insert(full.clone())
        {
            let _ = existing;
            ordered.push(full);
        }
    };

    // 1. Core ME Machines & Autocrafting Multiblocks
    const CORE_MACHINES: &[&str] = &[
        "controller",
        "drive",
        "me_chest",
        "io_port",
        "spatial_io_port",
        "spatial_pylon",
        "spatial_anchor",
        "interface",
        "pattern_provider",
        "molecular_assembler",
        "crafting_unit",
        "crafting_accelerator",
        "1k_crafting_storage",
        "4k_crafting_storage",
        "16k_crafting_storage",
        "64k_crafting_storage",
        "256k_crafting_storage",
        "crafting_monitor",
        "quantum_ring",
        "quantum_link",
        "condenser",
        "cell_workbench",
        "security_station",
        "wireless_access_point",
    ];
    // 2. Energy & Processing Machines
    const ENERGY_AND_MACHINES: &[&str] = &[
        "energy_acceptor",
        "energy_cell",
        "dense_energy_cell",
        "creative_energy_cell",
        "vibration_chamber",
        "crystal_resonance_generator",
        "charger",
        "crank",
        "grindstone",
        "inscriber",
        "growth_accelerator",
    ];
    // 3. World, Buds & Decorative Blocks
    const WORLD_AND_DECOR: &[&str] = &[
        "tiny_tnt",
        "light_detector",
        "quartz_fixture",
        "sky_stone_chest",
        "smooth_sky_stone_chest",
        "sky_stone_tank",
        "mysterious_cube",
        "not_so_mysterious_cube",
        "flawless_budding_quartz",
        "flawed_budding_quartz",
        "chipped_budding_quartz",
        "damaged_budding_quartz",
        "small_quartz_bud",
        "medium_quartz_bud",
        "large_quartz_bud",
        "quartz_cluster",
        "quartz_block",
        "quartz_stairs",
        "quartz_slab",
        "quartz_wall",
        "chiseled_quartz_block",
        "chiseled_quartz_stairs",
        "chiseled_quartz_slab",
        "chiseled_quartz_wall",
        "cut_quartz_block",
        "cut_quartz_stairs",
        "cut_quartz_slab",
        "cut_quartz_wall",
        "smooth_quartz_block",
        "smooth_quartz_stairs",
        "smooth_quartz_slab",
        "smooth_quartz_wall",
        "quartz_bricks",
        "quartz_brick_stairs",
        "quartz_brick_slab",
        "quartz_brick_wall",
        "quartz_pillar",
        "quartz_pillar_stairs",
        "quartz_pillar_slab",
        "quartz_pillar_wall",
        "quartz_glass",
        "quartz_vibrant_glass",
        "fluix_block",
        "fluix_stairs",
        "fluix_slab",
        "fluix_wall",
        "sky_stone_block",
        "sky_stone_stairs",
        "sky_stone_slab",
        "sky_stone_wall",
        "smooth_sky_stone_block",
        "smooth_sky_stone_stairs",
        "smooth_sky_stone_slab",
        "smooth_sky_stone_wall",
        "sky_stone_brick",
        "sky_stone_brick_stairs",
        "sky_stone_brick_slab",
        "sky_stone_brick_wall",
        "sky_stone_small_brick",
        "sky_stone_small_brick_stairs",
        "sky_stone_small_brick_slab",
        "sky_stone_small_brick_wall",
    ];
    // 4. Crystals, Dusts, Processors, Presses, Cores, Components & Upgrade Cards
    const MATERIALS_AND_COMPONENTS: &[&str] = &[
        "certus_quartz_crystal",
        "charged_certus_quartz_crystal",
        "certus_quartz_dust",
        "fluix_crystal",
        "fluix_dust",
        "fluix_pearl",
        "pure_certus_quartz_crystal",
        "pure_nether_quartz_crystal",
        "pure_fluix_crystal",
        "certus_crystal_seed",
        "nether_crystal_seed",
        "fluix_crystal_seed",
        "silicon",
        "ender_dust",
        "sky_dust",
        "matter_ball",
        "singularity",
        "quantum_entangled_singularity",
        "fluix_upgrade_smithing_template",
        "printed_logic_processor",
        "printed_calculation_processor",
        "printed_engineering_processor",
        "printed_silicon",
        "logic_processor",
        "calculation_processor",
        "engineering_processor",
        "logic_processor_press",
        "calculation_processor_press",
        "engineering_processor_press",
        "silicon_press",
        "name_press",
        "formation_core",
        "annihilation_core",
        "item_cell_housing",
        "fluid_cell_housing",
        "cell_component_1k",
        "cell_component_4k",
        "cell_component_16k",
        "cell_component_64k",
        "cell_component_256k",
        "spatial_cell_component_2",
        "spatial_cell_component_16",
        "spatial_cell_component_128",
        "blank_pattern",
        "wireless_receiver",
        "wireless_booster",
        "basic_card",
        "advanced_card",
        "redstone_card",
        "capacity_card",
        "void_card",
        "fuzzy_card",
        "speed_card",
        "inverter_card",
        "crafting_card",
        "equal_distribution_card",
        "energy_card",
    ];
    // 5. Tools, Weapons & Utilities
    const TOOLS_AND_UTILITIES: &[&str] = &[
        "guide",
        "meteorite_compass",
        "certus_quartz_wrench",
        "nether_quartz_wrench",
        "network_tool",
        "memory_card",
        "biometric_card",
        "charged_staff",
        "color_applicator",
        "entropy_manipulator",
        "matter_cannon",
        "wireless_terminal",
        "wireless_crafting_terminal",
        "view_cell",
        "certus_quartz_sword",
        "certus_quartz_pickaxe",
        "certus_quartz_axe",
        "certus_quartz_shovel",
        "certus_quartz_hoe",
        "certus_quartz_cutting_knife",
        "nether_quartz_sword",
        "nether_quartz_pickaxe",
        "nether_quartz_axe",
        "nether_quartz_shovel",
        "nether_quartz_hoe",
        "nether_quartz_cutting_knife",
        "fluix_sword",
        "fluix_pickaxe",
        "fluix_axe",
        "fluix_shovel",
        "fluix_hoe",
    ];
    // 6. Storage Cells & Portable Cells
    const STORAGE_CELLS: &[&str] = &[
        "creative_storage_cell",
        "item_storage_cell_1k",
        "item_storage_cell_4k",
        "item_storage_cell_16k",
        "item_storage_cell_64k",
        "item_storage_cell_256k",
        "fluid_storage_cell_1k",
        "fluid_storage_cell_4k",
        "fluid_storage_cell_16k",
        "fluid_storage_cell_64k",
        "fluid_storage_cell_256k",
        "spatial_storage_cell_2",
        "spatial_storage_cell_16",
        "spatial_storage_cell_128",
        "portable_item_cell_1k",
        "portable_item_cell_4k",
        "portable_item_cell_16k",
        "portable_item_cell_64k",
        "portable_item_cell_256k",
        "portable_fluid_cell_1k",
        "portable_fluid_cell_4k",
        "portable_fluid_cell_16k",
        "portable_fluid_cell_64k",
        "portable_fluid_cell_256k",
    ];
    // 7. Parts, Terminals, Buses & P2P Tunnels
    const PARTS_AND_TUNNELS: &[&str] = &[
        "cable_anchor",
        "quartz_fiber",
        "toggle_bus",
        "inverted_toggle_bus",
        "monitor",
        "semi_dark_monitor",
        "dark_monitor",
        "terminal",
        "crafting_terminal",
        "pattern_encoding_terminal",
        "pattern_access_terminal",
        "storage_monitor",
        "conversion_monitor",
        "cable_interface",
        "cable_pattern_provider",
        "cable_energy_acceptor",
        "import_bus",
        "export_bus",
        "storage_bus",
        "annihilation_plane",
        "formation_plane",
        "level_emitter",
        "energy_level_emitter",
        "me_p2p_tunnel",
        "redstone_p2p_tunnel",
        "item_p2p_tunnel",
        "fluid_p2p_tunnel",
        "fe_p2p_tunnel",
        "light_p2p_tunnel",
    ];

    for group in [
        CORE_MACHINES,
        ENERGY_AND_MACHINES,
        WORLD_AND_DECOR,
        MATERIALS_AND_COMPONENTS,
        TOOLS_AND_UTILITIES,
        STORAGE_CELLS,
        PARTS_AND_TUNNELS,
    ] {
        for &stem in group {
            let _ = seen.insert(stem);
            push_stem(stem);
        }
    }

    // 8. Cables grouped by tier (`fluix` first, then the 16 dye colors in AEColor::DYES order)
    for family in CABLE_FAMILIES {
        push_stem(&format!("fluix_{family}"));
        for color in AEColor::DYES {
            push_stem(&format!("{}_{family}", color.slug()));
        }
    }

    // 9. Paint Balls & Lumen Paint Balls
    for color in AEColor::DYES {
        push_stem(&format!("{}_paint_ball", color.slug()));
    }
    for color in AEColor::DYES {
        push_stem(&format!("{}_lumen_paint_ball", color.slug()));
    }

    // 10. Deterministic fallback for any ungrouped obtainable item
    let mut leftovers: Vec<&str> = available
        .iter()
        .copied()
        .filter(|id| !seen_dyn.contains(*id))
        .collect();
    leftovers.sort();
    for id in leftovers {
        ordered.push(id.to_string());
    }
    ordered
}

fn render_hmod_manifest() -> String {
    format!(
        "id = \"{AE2_MOD_ID}\"\n\
         name = \"Applied Energistics 2\"\n\
         version = \"{AE2_VERSION}\"\n\
         description = \"Matter, Energy, ME Networks & Autocrafting (Horizon Rust Edition)\"\n\
         authors = [\"AlgorithmX2\", \"AE2 Contributors\", \"Mkkkim244\"]\n\
         api = \"0.2\"\n\
         side = \"both\"\n\
         capabilities = [\"registries\"]\n"
    )
}

fn enum_prop(vals: &[&str]) -> StateProperty {
    StateProperty::Enum {
        values: vals.iter().map(|s| (*s).to_string()).collect(),
    }
}

const FACING_6: &[&str] = &["down", "up", "north", "south", "west", "east"];
const SPIN_4: &[&str] = &["0", "1", "2", "3"];
const FULLNESS_5: &[&str] = &["0", "1", "2", "3", "4"];

fn build_block_decl(name: &str) -> BlockDecl {
    if name == "cable_bus" {
        return build_cable_bus_decl();
    }
    if name == "paint" {
        let mut d = BlockDecl::new("minecraft:stone");
        d.item = false;
        d.properties.occludes = Some(false);
        d.properties.render_shape = Some(RenderShape::EntityblockAnimated);
        d.properties.hardness = Some(0.0);
        d.shapes = Some(BlockShapes::empty());
        d.collision_shapes = Some(BlockShapes::empty());
        return d;
    }

    let template = if name.ends_with("_stairs") {
        "minecraft:stone_stairs"
    } else if name.ends_with("_slab") {
        "minecraft:stone_slab"
    } else if name.ends_with("_wall") {
        "minecraft:cobblestone_wall"
    } else if name == "quartz_pillar" {
        "minecraft:quartz_pillar"
    } else if name == "quartz_glass" || name == "quartz_vibrant_glass" {
        "minecraft:glass"
    } else if name == "tiny_tnt" {
        "minecraft:tnt"
    } else if matches!(
        name,
        "drive"
            | "me_chest"
            | "inscriber"
            | "charger"
            | "interface"
            | "pattern_provider"
            | "molecular_assembler"
            | "cell_workbench"
            | "io_port"
            | "condenser"
            | "spatial_io_port"
            | "spatial_anchor"
            | "vibration_chamber"
            | "sky_stone_chest"
            | "smooth_sky_stone_chest"
            | "wireless_access_point"
            | "security_station"
            | "grindstone"
            | "quantum_link"
            | "crafting_unit"
            | "crafting_accelerator"
            | "crafting_monitor"
            | "1k_crafting_storage"
            | "4k_crafting_storage"
            | "16k_crafting_storage"
            | "64k_crafting_storage"
            | "256k_crafting_storage"
    ) {
        // Any vanilla menu-opening template triggers `PlayerEffect::OpenMenu` -> `open_mod_menu`,
        // while `smithing_table` adds zero extra vanilla blockstate properties.
        "minecraft:smithing_table"
    } else {
        "minecraft:iron_block"
    };

    let mut d = BlockDecl::new(template);
    d.properties.hardness = Some(
        if name.starts_with("sky_stone") || name.starts_with("smooth_sky_stone") {
            50.0
        } else if matches!(name, "mysterious_cube" | "not_so_mysterious_cube") {
            10.0
        } else if name.ends_with("_budding_quartz")
            || name.ends_with("_quartz_bud")
            || name == "quartz_cluster"
        {
            1.5
        } else if name == "crank" {
            1.5
        } else if matches!(
            name,
            "quartz_glass" | "quartz_vibrant_glass" | "quartz_fixture" | "light_detector"
        ) {
            0.3
        } else if name == "tiny_tnt" {
            0.0
        } else {
            2.2
        },
    );
    d.properties.explosion_resistance = Some(
        if name.starts_with("sky_stone")
            || name.starts_with("smooth_sky_stone")
            || matches!(name, "mysterious_cube" | "not_so_mysterious_cube")
        {
            150.0
        } else if name.ends_with("_budding_quartz")
            || name.ends_with("_quartz_bud")
            || name == "quartz_cluster"
        {
            1.5
        } else if name == "crank" {
            3.0
        } else if matches!(
            name,
            "quartz_glass" | "quartz_vibrant_glass" | "quartz_fixture" | "light_detector"
        ) {
            0.3
        } else if name == "tiny_tnt" {
            0.0
        } else {
            6.0
        },
    );
    d.properties.requires_tool = Some(!matches!(
        name,
        "tiny_tnt" | "quartz_glass" | "quartz_vibrant_glass" | "crank" | "quartz_fixture" | "light_detector"
    ));

    d.properties.sounds = Some(
        if matches!(name, "quartz_glass" | "quartz_vibrant_glass" | "sky_stone_tank") {
            "minecraft:glass".into()
        } else if name.ends_with("_quartz_bud") || name == "quartz_cluster" {
            "minecraft:amethyst_cluster".into()
        } else if name.ends_with("_budding_quartz")
            || name.starts_with("quartz_")
            || name.starts_with("chiseled_quartz_")
            || name.starts_with("cut_quartz_")
            || name.starts_with("smooth_quartz_")
            || name.starts_with("fluix_")
        {
            "minecraft:amethyst_block".into()
        } else if name == "crank" {
            "minecraft:oak_planks".into()
        } else if name == "tiny_tnt" {
            "minecraft:grass_block".into()
        } else if name.starts_with("sky_stone")
            || name.starts_with("smooth_sky_stone")
            || matches!(name, "mysterious_cube" | "not_so_mysterious_cube" | "grindstone")
        {
            "minecraft:stone".into()
        } else {
            "minecraft:iron_block".into()
        },
    );

    if matches!(
        name,
        "quartz_glass"
            | "quartz_vibrant_glass"
            | "spatial_pylon"
            | "quantum_link"
            | "quantum_ring"
            | "charger"
            | "crank"
            | "inscriber"
            | "small_quartz_bud"
            | "medium_quartz_bud"
            | "large_quartz_bud"
            | "quartz_cluster"
            | "light_detector"
            | "quartz_fixture"
            | "sky_stone_tank"
            | "sky_stone_chest"
            | "smooth_sky_stone_chest"
            | "tiny_tnt"
            | "wireless_access_point"
    ) {
        d.properties.occludes = Some(false);
    }

    match name {
        "quartz_vibrant_glass" => d.properties.light = Some(15),
        "quartz_fixture" => d.properties.light = Some(14),
        "spatial_pylon" => d.properties.light = Some(8),
        "small_quartz_bud" => d.properties.light = Some(1),
        "medium_quartz_bud" => d.properties.light = Some(2),
        "large_quartz_bud" => d.properties.light = Some(4),
        "quartz_cluster" => d.properties.light = Some(5),
        _ => {}
    }

    if matches!(
        name,
        "flawless_budding_quartz"
            | "flawed_budding_quartz"
            | "chipped_budding_quartz"
            | "damaged_budding_quartz"
    ) {
        d.properties.random_ticks = Some(crate::horizon_schema::RandomTicks::All(true));
    }

    if name == "sky_stone_chest" || name == "smooth_sky_stone_chest" {
        d.properties.render_shape = Some(RenderShape::Model);
    }

    // Exact upstream state_properties alignment for Horizon BlockStateDefinition::bind
    match name {
        "controller" => {
            d.state_properties.insert(
                "type".into(),
                enum_prop(&["block", "column_x", "column_y", "column_z", "inside_a", "inside_b"]),
            );
            d.state_properties
                .insert("state".into(), enum_prop(&["offline", "online", "conflicted"]));
            d.default_state.insert("type".into(), "block".into());
            d.default_state.insert("state".into(), "offline".into());
            d.state_light = Some(StateLight {
                property: "state".into(),
                properties: Vec::new(),
                values: BTreeMap::from([
                    ("offline".into(), 0),
                    ("online".into(), 8),
                    ("conflicted".into(), 6),
                ]),
                default: Some(0),
            });
        }
        "1k_crafting_storage"
        | "4k_crafting_storage"
        | "16k_crafting_storage"
        | "64k_crafting_storage"
        | "256k_crafting_storage"
        | "crafting_accelerator"
        | "crafting_unit"
        | "quantum_link"
        | "quantum_ring" => {
            d.state_properties.insert("formed".into(), StateProperty::Boolean {});
            d.default_state.insert("formed".into(), "false".into());
        }
        "crafting_monitor" => {
            d.state_properties.insert("facing".into(), enum_prop(FACING_6));
            d.state_properties.insert("formed".into(), StateProperty::Boolean {});
            d.default_state.insert("facing".into(), "north".into());
            d.default_state.insert("formed".into(), "false".into());
        }
        "energy_cell" | "dense_energy_cell" => {
            d.state_properties
                .insert("fullness".into(), enum_prop(FULLNESS_5));
            d.default_state.insert("fullness".into(), "0".into());
        }
        "charger" | "drive" | "inscriber" => {
            d.state_properties.insert("facing".into(), enum_prop(FACING_6));
            d.state_properties.insert("spin".into(), enum_prop(SPIN_4));
            d.default_state.insert("facing".into(), "north".into());
            d.default_state.insert("spin".into(), "0".into());
        }
        "io_port" | "spatial_io_port" => {
            d.state_properties.insert("facing".into(), enum_prop(FACING_6));
            d.state_properties.insert("spin".into(), enum_prop(SPIN_4));
            d.state_properties.insert("powered".into(), StateProperty::Boolean {});
            d.default_state.insert("facing".into(), "north".into());
            d.default_state.insert("spin".into(), "0".into());
            d.default_state.insert("powered".into(), "false".into());
        }
        "me_chest" => {
            d.state_properties.insert("facing".into(), enum_prop(FACING_6));
            d.state_properties.insert("spin".into(), enum_prop(SPIN_4));
            d.state_properties
                .insert("lights_on".into(), StateProperty::Boolean {});
            d.default_state.insert("facing".into(), "north".into());
            d.default_state.insert("spin".into(), "0".into());
            d.default_state.insert("lights_on".into(), "false".into());
        }
        "vibration_chamber" => {
            d.state_properties.insert("facing".into(), enum_prop(FACING_6));
            d.state_properties.insert("spin".into(), enum_prop(SPIN_4));
            d.state_properties.insert("active".into(), StateProperty::Boolean {});
            d.default_state.insert("facing".into(), "north".into());
            d.default_state.insert("spin".into(), "0".into());
            d.default_state.insert("active".into(), "false".into());
        }
        "crank"
        | "crystal_resonance_generator"
        | "small_quartz_bud"
        | "medium_quartz_bud"
        | "large_quartz_bud"
        | "quartz_cluster" => {
            d.state_properties.insert("facing".into(), enum_prop(FACING_6));
            d.default_state.insert("facing".into(), "up".into());
        }
        "growth_accelerator" | "spatial_anchor" => {
            d.state_properties.insert("facing".into(), enum_prop(FACING_6));
            d.state_properties.insert("powered".into(), StateProperty::Boolean {});
            d.default_state.insert("facing".into(), "north".into());
            d.default_state.insert("powered".into(), "false".into());
        }
        "light_detector" | "quartz_fixture" => {
            d.state_properties.insert("facing".into(), enum_prop(FACING_6));
            d.state_properties.insert("odd".into(), StateProperty::Boolean {});
            d.default_state.insert("facing".into(), "north".into());
            d.default_state.insert("odd".into(), "false".into());
        }
        "molecular_assembler" => {
            d.state_properties.insert("powered".into(), StateProperty::Boolean {});
            d.default_state.insert("powered".into(), "false".into());
        }
        "pattern_provider" => {
            d.state_properties.insert(
                "push_direction".into(),
                enum_prop(&["all", "down", "east", "north", "south", "up", "west"]),
            );
            d.default_state.insert("push_direction".into(), "all".into());
        }
        "wireless_access_point" => {
            d.state_properties.insert("facing".into(), enum_prop(FACING_6));
            d.state_properties
                .insert("state".into(), enum_prop(&["off", "on", "has_channel"]));
            d.default_state.insert("facing".into(), "up".into());
            d.default_state.insert("state".into(), "off".into());
        }
        "sky_stone_chest" | "smooth_sky_stone_chest" | "grindstone" => {
            d.state_properties
                .insert("facing".into(), enum_prop(&["north", "south", "west", "east"]));
            d.default_state.insert("facing".into(), "north".into());
        }
        "security_station" => {
            d.state_properties
                .insert("facing".into(), enum_prop(&["north", "south", "west", "east"]));
            d.state_properties.insert("powered".into(), StateProperty::Boolean {});
            d.default_state.insert("facing".into(), "north".into());
            d.default_state.insert("powered".into(), "false".into());
        }
        _ => {}
    }

    match name {
        "tiny_tnt" => {
            let s = BlockShapes::uniform(vec![[0.25, 0.0, 0.25, 0.75, 0.5, 0.75]]);
            d.shapes = Some(s.clone());
            d.collision_shapes = Some(s);
        }
        "sky_stone_chest" | "smooth_sky_stone_chest" => {
            let s = BlockShapes::uniform(vec![[0.0625, 0.0, 0.0625, 0.9375, 0.875, 0.9375]]);
            d.shapes = Some(s.clone());
            d.collision_shapes = Some(s);
        }
        "quantum_link" | "quantum_ring" => {
            let s = BlockShapes::uniform(vec![[0.125, 0.125, 0.125, 0.875, 0.875, 0.875]]);
            d.shapes = Some(s.clone());
            d.collision_shapes = Some(s);
        }
        "crank" => {
            let s = facing_6_shapes(0.3125, 0.6875, 0.6875);
            d.shapes = Some(s.clone());
            d.collision_shapes = Some(s);
        }
        "quartz_fixture" | "light_detector" => {
            d.shapes = Some(facing_6_shapes(0.3125, 0.6875, 0.4375));
            d.collision_shapes = Some(BlockShapes::empty());
        }
        "wireless_access_point" => {
            let s = facing_6_shapes(0.25, 0.75, 0.75);
            d.shapes = Some(s.clone());
            d.collision_shapes = Some(s);
        }
        "small_quartz_bud" => {
            let s = facing_6_shapes(0.25, 0.75, 0.1875);
            d.shapes = Some(s.clone());
            d.collision_shapes = Some(s);
        }
        "medium_quartz_bud" => {
            let s = facing_6_shapes(0.1875, 0.8125, 0.25);
            d.shapes = Some(s.clone());
            d.collision_shapes = Some(s);
        }
        "large_quartz_bud" => {
            let s = facing_6_shapes(0.1875, 0.8125, 0.3125);
            d.shapes = Some(s.clone());
            d.collision_shapes = Some(s);
        }
        "quartz_cluster" => {
            let s = facing_6_shapes(0.1875, 0.8125, 0.4375);
            d.shapes = Some(s.clone());
            d.collision_shapes = Some(s);
        }
        _ => {}
    }

    d
}

fn facing_6_shapes(a: f64, b: f64, h: f64) -> BlockShapes {
    let values = BTreeMap::from([
        ("up".into(), vec![[a, 0.0, a, b, h, b]]),
        ("down".into(), vec![[a, 1.0 - h, a, b, 1.0, b]]),
        ("south".into(), vec![[a, a, 0.0, b, b, h]]),
        ("north".into(), vec![[a, a, 1.0 - h, b, b, 1.0]]),
        ("east".into(), vec![[0.0, a, a, h, b, b]]),
        ("west".into(), vec![[1.0 - h, a, a, 1.0, b, b]]),
    ]);
    BlockShapes {
        property: "facing".into(),
        properties: Vec::new(),
        values,
        default: Some(vec![[a, 0.0, a, b, h, b]]),
    }
}

/// 1,024-state collision + light table for `ae2:cable_bus` (8 booleans × 4 light tiers = 1,024 states).
fn build_cable_bus_decl() -> BlockDecl {
    let mut d = BlockDecl::new("minecraft:glass");
    d.item = false;
    d.properties = BlockProperties {
        hardness: Some(1.5),
        explosion_resistance: Some(6.0),
        requires_tool: Some(false),
        render_shape: Some(RenderShape::EntityblockAnimated),
        occludes: Some(false),
        ..BlockProperties::default()
    };

    for prop in [
        "north",
        "south",
        "east",
        "west",
        "up",
        "down",
        "solid_facade",
        "waterlogged",
    ] {
        d.state_properties.insert(prop.into(), StateProperty::Boolean {});
        d.default_state.insert(prop.into(), "false".into());
    }
    d.state_properties
        .insert("light_tier".into(), enum_prop(&["0", "5", "11", "15"]));
    d.default_state.insert("light_tier".into(), "0".into());

    let mut light_vals = BTreeMap::new();
    light_vals.insert("0".into(), 0u8);
    light_vals.insert("5".into(), 5u8);
    light_vals.insert("11".into(), 11u8);
    light_vals.insert("15".into(), 15u8);
    d.state_light = Some(StateLight {
        property: "light_tier".into(),
        properties: Vec::new(),
        values: light_vals,
        default: Some(0),
    });

    let mut shape_values = BTreeMap::new();
    for mask in 0u8..128 {
        let solid_facade = (mask & 64) != 0;
        let boxes = if solid_facade {
            vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]
        } else {
            let mut b = vec![[0.375, 0.375, 0.375, 0.625, 0.625, 0.625]];
            if (mask & 1) != 0 {
                b.push([0.375, 0.375, 0.0, 0.625, 0.625, 0.375]);
            }
            if (mask & 2) != 0 {
                b.push([0.375, 0.375, 0.625, 0.625, 0.625, 1.0]);
            }
            if (mask & 4) != 0 {
                b.push([0.625, 0.375, 0.375, 1.0, 0.625, 0.625]);
            }
            if (mask & 8) != 0 {
                b.push([0.0, 0.375, 0.375, 0.375, 0.625, 0.625]);
            }
            if (mask & 16) != 0 {
                b.push([0.375, 0.625, 0.375, 0.625, 1.0, 0.625]);
            }
            if (mask & 32) != 0 {
                b.push([0.375, 0.0, 0.375, 0.625, 0.375, 0.625]);
            }
            b
        };
        let key = format!(
            "{},{},{},{},{},{},{}",
            if (mask & 1) != 0 { "true" } else { "false" },
            if (mask & 2) != 0 { "true" } else { "false" },
            if (mask & 4) != 0 { "true" } else { "false" },
            if (mask & 8) != 0 { "true" } else { "false" },
            if (mask & 16) != 0 { "true" } else { "false" },
            if (mask & 32) != 0 { "true" } else { "false" },
            if solid_facade { "true" } else { "false" },
        );
        shape_values.insert(key, boxes);
    }

    let shapes = BlockShapes {
        property: String::new(),
        properties: vec![
            "north".into(),
            "south".into(),
            "east".into(),
            "west".into(),
            "up".into(),
            "down".into(),
            "solid_facade".into(),
        ],
        values: shape_values,
        default: Some(vec![[0.375, 0.375, 0.375, 0.625, 0.625, 0.625]]),
    };
    d.shapes = Some(shapes.clone());
    d.collision_shapes = Some(shapes);
    d
}

fn build_item_decl(name: &str) -> ItemDecl {
    let template = match name {
        "certus_quartz_pickaxe" | "nether_quartz_pickaxe" => "minecraft:iron_pickaxe",
        "fluix_pickaxe" => "minecraft:diamond_pickaxe",
        "certus_quartz_axe" | "nether_quartz_axe" => "minecraft:iron_axe",
        "fluix_axe" => "minecraft:diamond_axe",
        "certus_quartz_shovel" | "nether_quartz_shovel" => "minecraft:iron_shovel",
        "fluix_shovel" => "minecraft:diamond_shovel",
        "certus_quartz_hoe" | "nether_quartz_hoe" => "minecraft:iron_hoe",
        "fluix_hoe" => "minecraft:diamond_hoe",
        "certus_quartz_sword" | "nether_quartz_sword" => "minecraft:iron_sword",
        "fluix_sword" => "minecraft:diamond_sword",
        "guide" => "minecraft:paper",
        _ => "minecraft:paper",
    };

    let mut d = ItemDecl::new(template);
    let stack_1 = matches!(
        name,
        "entropy_manipulator"
            | "matter_cannon"
            | "color_applicator"
            | "charged_staff"
            | "wireless_terminal"
            | "wireless_crafting_terminal"
            | "network_tool"
            | "memory_card"
            | "meteorite_compass"
            | "certus_quartz_wrench"
            | "nether_quartz_wrench"
            | "certus_quartz_cutting_knife"
            | "nether_quartz_cutting_knife"
            | "creative_storage_cell"
            | "view_cell"
            | "guide"
            | "crafting_pattern"
            | "processing_pattern"
            | "smithing_table_pattern"
            | "stonecutting_pattern"
            | "debug_card"
            | "debug_eraser"
            | "debug_meteorite_placer"
            | "debug_replicator_card"
            | "biometric_card"
            | "quantum_entangled_singularity"
    ) || name.starts_with("item_storage_cell_")
        || name.starts_with("fluid_storage_cell_")
        || name.starts_with("portable_")
        || name.starts_with("spatial_storage_cell_")
        || name.ends_with("_press");

    if stack_1 && template == "minecraft:paper" {
        d.max_stack_size = Some(1);
    }
    if matches!(name, "creative_storage_cell" | "singularity" | "quantum_entangled_singularity") {
        d.rarity = Some(Rarity::Rare);
    } else if name == "fluix_upgrade_smithing_template" {
        d.rarity = Some(Rarity::Uncommon);
    }

    if let Some(stem) = name.strip_prefix("certus_quartz_")
        && matches!(stem, "pickaxe" | "axe" | "shovel" | "hoe" | "sword")
    {
        d.components.insert("minecraft:max_damage".into(), json!(250));
        d.components.insert(
            "minecraft:repairable".into(),
            json!({ "items": "ae2:certus_quartz_crystal" }),
        );
    } else if let Some(stem) = name.strip_prefix("nether_quartz_")
        && matches!(stem, "pickaxe" | "axe" | "shovel" | "hoe" | "sword")
    {
        d.components.insert("minecraft:max_damage".into(), json!(250));
        d.components.insert(
            "minecraft:repairable".into(),
            json!({ "items": "minecraft:quartz" }),
        );
    } else if let Some(stem) = name.strip_prefix("fluix_")
        && matches!(stem, "pickaxe" | "axe" | "shovel" | "hoe" | "sword")
    {
        d.components.insert("minecraft:max_damage".into(), json!(750));
        d.components.insert(
            "minecraft:repairable".into(),
            json!({ "items": "ae2:fluix_crystal" }),
        );
    } else if matches!(name, "certus_quartz_cutting_knife" | "nether_quartz_cutting_knife") {
        d.components.insert("minecraft:max_damage".into(), json!(50));
    } else if name == "charged_staff" {
        d.components.insert(
            "minecraft:attribute_modifiers".into(),
            json!([{
                "type": "minecraft:attack_damage",
                "id": "ae2:charged_staff_damage",
                "amount": 5.0,
                "operation": "add_value",
                "slot": "mainhand"
            }]),
        );
    }

    d
}

fn menu_simple(slots: u16) -> MenuTypeDecl {
    MenuTypeDecl {
        slots,
        data_slots: 4,
        results: Vec::new(),
        crafting: None,
        links: None,
    }
}

fn build_ae2_menus() -> Vec<(&'static str, MenuTypeDecl)> {
    vec![
        ("me_terminal", menu_simple(9)),
        (
            "crafting_terminal",
            MenuTypeDecl {
                slots: 19,
                data_slots: 4,
                results: Vec::new(),
                crafting: Some(MenuCrafting {
                    grid: 9,
                    size: 3,
                    result: 18,
                }),
                links: None,
            },
        ),
        ("pattern_encoding_terminal", menu_simple(28)),
        ("pattern_access_terminal", menu_simple(28)),
        ("wireless_terminal", menu_simple(9)),
        (
            "wireless_crafting_terminal",
            MenuTypeDecl {
                slots: 19,
                data_slots: 4,
                results: Vec::new(),
                crafting: Some(MenuCrafting {
                    grid: 9,
                    size: 3,
                    result: 18,
                }),
                links: None,
            },
        ),
        ("portable_item_cell", menu_simple(9)),
        ("portable_fluid_cell", menu_simple(9)),
        ("drive", menu_simple(10)),
        ("me_chest", menu_simple(2)),
        (
            "inscriber",
            MenuTypeDecl {
                slots: 8,
                data_slots: 4,
                results: vec![3],
                crafting: None,
                links: None,
            },
        ),
        ("charger", menu_simple(1)),
        ("interface", menu_simple(22)),
        ("pattern_provider", menu_simple(10)),
        ("molecular_assembler", menu_simple(15)),
        ("cell_workbench", menu_simple(69)),
        ("io_port", menu_simple(17)),
        ("condenser", menu_simple(3)),
        ("storage_bus", menu_simple(68)),
        ("import_bus", menu_simple(13)),
        ("export_bus", menu_simple(13)),
        ("level_emitter", menu_simple(5)),
        ("energy_level_emitter", menu_simple(1)),
        ("formation_plane", menu_simple(68)),
        ("annihilation_plane", menu_simple(5)),
        ("qnb", menu_simple(1)),
        ("spatial_io_port", menu_simple(2)),
        ("spatial_anchor", menu_simple(1)),
        ("vibration_chamber", menu_simple(5)),
        ("sky_chest", menu_simple(27)),
        ("network_status", menu_simple(1)),
        ("network_tool", menu_simple(9)),
        ("craft_amount", menu_simple(1)),
        ("craft_confirm", menu_simple(1)),
        ("crafting_cpu", menu_simple(1)),
        ("crafting_status", menu_simple(1)),
        ("wireless_access_point", menu_simple(1)),
        (
            "quartz_knife",
            MenuTypeDecl {
                slots: 2,
                data_slots: 0,
                results: vec![1],
                crafting: None,
                links: None,
            },
        ),
        ("security_station", menu_simple(6)),
        (
            "grindstone",
            MenuTypeDecl {
                slots: 7,
                data_slots: 2,
                results: vec![3, 4, 5],
                crafting: None,
                links: None,
            },
        ),
        (
            "priority",
            MenuTypeDecl {
                slots: 1,
                data_slots: 1,
                results: Vec::new(),
                crafting: None,
                links: None,
            },
        ),
    ]
}

fn solid_rgba_16x16(rgb: [u8; 3], border_rgb: [u8; 3]) -> Result<Vec<u8>, String> {
    let mut rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let idx = (y * 16 + x) * 4;
            let c = if x == 0 || y == 0 || x == 15 || y == 15 {
                border_rgb
            } else {
                rgb
            };
            rgba[idx] = c[0];
            rgba[idx + 1] = c[1];
            rgba[idx + 2] = c[2];
            rgba[idx + 3] = 255;
        }
    }
    encode_png_rgba(16, 16, &rgba)
}

fn anim_strip_16x32(c1: [u8; 3], c2: [u8; 3]) -> Result<Vec<u8>, String> {
    let mut rgba = vec![0u8; 16 * 32 * 4];
    for y in 0..32 {
        let c = if y < 16 { c1 } else { c2 };
        for x in 0..16 {
            let idx = (y * 16 + x) * 4;
            rgba[idx] = c[0];
            rgba[idx + 1] = c[1];
            rgba[idx + 2] = c[2];
            rgba[idx + 3] = 255;
        }
    }
    encode_png_rgba(16, 32, &rgba)
}

fn populate_cleanroom_assets_and_data(files: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    // Core procedural textures for all blocks, items, cables, GUIs, and sprites
    let fluix_png = solid_rgba_16x16(
        AEColor::unpack_rgb(AEColor::Transparent.medium_variant()),
        AEColor::unpack_rgb(AEColor::Transparent.black_variant()),
    )?;
    let certus_png = solid_rgba_16x16([165, 215, 255], [90, 140, 190])?;
    let sky_png = solid_rgba_16x16([52, 56, 62], [32, 34, 38])?;
    let controller_anim = anim_strip_16x32([90, 60, 180], [60, 190, 255])?;
    let gui_bg = encode_png_rgba(256, 256, &vec![200u8; 256 * 256 * 4])?;
    let sprite_btn = encode_png_rgba(200, 20, &vec![190u8; 200 * 20 * 4])?;

    for name in UPSTREAM_BLOCKS.iter().chain(CLASSIC_BLOCKS.iter()) {
        let tex = if name.contains("sky_stone") || matches!(*name, "mysterious_cube" | "not_so_mysterious_cube") {
            &sky_png
        } else if name.contains("quartz") || name.contains("spatial") {
            &certus_png
        } else {
            &fluix_png
        };
        files.insert(format!("assets/ae2/textures/block/{name}.png"), tex.clone());
        files.insert(
            format!("assets/ae2/blockstates/{name}.json"),
            serde_json::to_vec_pretty(&json!({
                "variants": { "": { "model": format!("ae2:block/{name}") } }
            }))
            .map_err(|e| e.to_string())?,
        );
        files.insert(
            format!("assets/ae2/models/block/{name}.json"),
            serde_json::to_vec_pretty(&json!({
                "parent": "minecraft:block/cube_all",
                "textures": { "all": format!("ae2:block/{name}") }
            }))
            .map_err(|e| e.to_string())?,
        );
        files.insert(
            format!("assets/ae2/items/{name}.json"),
            serde_json::to_vec_pretty(&json!({
                "model": { "type": "minecraft:model", "model": format!("ae2:block/{name}") }
            }))
            .map_err(|e| e.to_string())?,
        );
        files.insert(
            format!("data/ae2/loot_table/blocks/{name}.json"),
            serde_json::to_vec_pretty(&mc26_3_block_self_drop_loot_table(&format!("ae2:{name}")))
                .map_err(|e| e.to_string())?,
        );
    }

    // Animated controller lights texture + .mcmeta
    files.insert(
        "assets/ae2/textures/block/controller_lights.png".into(),
        controller_anim,
    );
    files.insert(
        "assets/ae2/textures/block/controller_lights.png.mcmeta".into(),
        serde_json::to_vec_pretty(&json!({ "animation": { "frametime": 25, "interpolate": true } }))
            .map_err(|e| e.to_string())?,
    );

    // GUI textures & 9-slice sprite metadata
    for gui in [
        "terminal",
        "crafting",
        "inscriber",
        "drive",
        "interface",
        "pattern_provider",
        "molecular_assembler",
        "spatialio",
        "condenser",
        "cellworkbench",
        "io_port",
        "storagebus",
        "networkstatus",
        "states",
    ] {
        files.insert(format!("assets/ae2/textures/guis/{gui}.png"), gui_bg.clone());
        files.insert(
            format!("assets/ae2/textures/gui/ae2_screens/{gui}.png"),
            gui_bg.clone(),
        );
    }
    for spr in ["button", "button_disabled", "button_highlighted"] {
        files.insert(
            format!("assets/ae2/textures/gui/sprites/{spr}.png"),
            sprite_btn.clone(),
        );
        files.insert(
            format!("assets/ae2/textures/gui/sprites/{spr}.png.mcmeta"),
            serde_json::to_vec_pretty(&json!({
                "gui": { "scaling": { "type": "nine_slice", "width": 200, "height": 20, "border": 3 } }
            }))
            .map_err(|e| e.to_string())?,
        );
    }

    for name in all_standalone_item_ids() {
        let color_rgb = AEColor::ALL
            .iter()
            .find(|c| name.starts_with(&format!("{}_", c.slug())))
            .map(|c| AEColor::unpack_rgb(c.medium_variant()))
            .unwrap_or([160, 195, 240]);
        let dark_rgb = [
            color_rgb[0].saturating_sub(45),
            color_rgb[1].saturating_sub(45),
            color_rgb[2].saturating_sub(45),
        ];
        files.insert(
            format!("assets/ae2/textures/item/{name}.png"),
            solid_rgba_16x16(color_rgb, dark_rgb)?,
        );
        files.insert(
            format!("assets/ae2/models/item/{name}.json"),
            serde_json::to_vec_pretty(&json!({
                "parent": "minecraft:item/generated",
                "textures": { "layer0": format!("ae2:item/{name}") }
            }))
            .map_err(|e| e.to_string())?,
        );
        files.insert(
            format!("assets/ae2/items/{name}.json"),
            serde_json::to_vec_pretty(&json!({
                "model": { "type": "minecraft:model", "model": format!("ae2:item/{name}") }
            }))
            .map_err(|e| e.to_string())?,
        );
    }

    // Minimal cleanroom screen stylesheet + knowledge guide + core recipes + tags + structures
    files.insert(
        "assets/ae2/screens/common/palette.json".into(),
        serde_json::to_vec_pretty(&json!({
            "palette": { "DEFAULT_TEXT_COLOR": "#413f54", "ERROR": "#CE2401" }
        }))
        .map_err(|e| e.to_string())?,
    );
    files.insert(
        "assets/ae2/screens/terminals/terminal.json".into(),
        serde_json::to_vec_pretty(&json!({
            "background": { "texture": "guis/terminal.png", "srcRect": [0, 0, 195, 204] }
        }))
        .map_err(|e| e.to_string())?,
    );
    crate::screen_pack::pack_screen_index(files)?;
    crate::guideme_compiler::install_cleanroom_guide(files)?;

    // Bilingual cleanroom lang files
    let mut en = Map::new();
    let mut zh = Map::new();
    let native_en: Map<String, Value> =
        serde_json::from_str(include_str!("../../mods/ae2_native/api/data/lang/en_us.json"))
            .map_err(|e| format!("parse embedded cleanroom en_us.json: {e}"))?;
    let native_zh: Map<String, Value> =
        serde_json::from_str(include_str!("../../mods/ae2_native/api/data/lang/zh_cn.json"))
            .map_err(|e| format!("parse embedded cleanroom zh_cn.json: {e}"))?;
    en.insert("itemGroup.ae2.main".into(), Value::String("Applied Energistics 2".into()));
    en.insert("itemGroup.ae2.facades".into(), Value::String("AE2 Cable Facades".into()));
    zh.insert("itemGroup.ae2.main".into(), Value::String("应用能源 2".into()));
    zh.insert("itemGroup.ae2.facades".into(), Value::String("AE2 线缆伪装板".into()));
    for &b in UPSTREAM_BLOCKS.iter().chain(CLASSIC_BLOCKS.iter()) {
        en.insert(format!("block.ae2.{b}"), Value::String(title_case(b)));
        let zh_name = native_zh
            .get(&format!("ae2.ui.screen.{b}"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| title_case(b));
        zh.insert(format!("block.ae2.{b}"), Value::String(zh_name));
    }
    for i in all_standalone_item_ids() {
        en.insert(format!("item.ae2.{i}"), Value::String(title_case(&i)));
        let zh_name = native_zh
            .get(&format!("ae2.ui.screen.{i}"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| title_case(&i));
        zh.insert(format!("item.ae2.{i}"), Value::String(zh_name));
    }
    en.insert("entity.ae2.fluix_researcher".into(), Value::String("Fluix Researcher".into()));
    en.insert("entity.ae2.tiny_tnt_primed".into(), Value::String("Primed Tiny TNT".into()));
    zh.insert("entity.ae2.fluix_researcher".into(), Value::String("福鲁伊克斯研究员".into()));
    zh.insert("entity.ae2.tiny_tnt_primed".into(), Value::String("点燃的迷你TNT".into()));
    for (k, v) in native_en {
        en.insert(k, v);
    }
    for (k, v) in native_zh {
        zh.insert(k, v);
    }
    files.insert(
        "assets/ae2/lang/en_us.json".into(),
        serde_json::to_vec_pretty(&Value::Object(en)).map_err(|e| e.to_string())?,
    );
    files.insert(
        "assets/ae2/lang/zh_cn.json".into(),
        serde_json::to_vec_pretty(&Value::Object(zh)).map_err(|e| e.to_string())?,
    );

    // Core survival recipes & tags
    files.insert(
        "data/ae2/recipe/network/blocks/controller.json".into(),
        serde_json::to_vec_pretty(&mc26_3_shaped_recipe(
            "misc",
            &["aba", "bcb", "aba"],
            &[
                ("a", "ae2:smooth_sky_stone_block"),
                ("b", "ae2:fluix_crystal"),
                ("c", "ae2:engineering_processor"),
            ],
            "ae2:controller",
            1,
        ))
        .map_err(|e| e.to_string())?,
    );
    files.insert(
        "data/ae2/recipe/network/cables/glass_fluix.json".into(),
        serde_json::to_vec_pretty(&mc26_3_shaped_recipe(
            "misc",
            &["aba"],
            &[("a", "ae2:fluix_crystal"), ("b", "ae2:quartz_fiber")],
            "ae2:fluix_glass_cable",
            4,
        ))
        .map_err(|e| e.to_string())?,
    );
    files.insert(
        "data/ae2/recipe/misc/guide.json".into(),
        serde_json::to_vec_pretty(&mc26_3_shapeless_recipe(
            "misc",
            &["minecraft:book", "ae2:certus_quartz_crystal"],
            "ae2:guide",
            1,
        ))
        .map_err(|e| e.to_string())?,
    );

    let cleanroom_shaped: &[(&str, &[&str], &[(&str, &str)], &str, u32)] = &[
        (
            "network/cables/quartz_fiber.json",
            &["aaa", "bbb", "aaa"],
            &[("a", "minecraft:glass"), ("b", "ae2:certus_quartz_dust")],
            "ae2:quartz_fiber",
            3,
        ),
        (
            "network/blocks/energy_acceptor.json",
            &["aba", "bcb", "aba"],
            &[
                ("a", "minecraft:iron_ingot"),
                ("b", "ae2:quartz_glass"),
                ("c", "minecraft:copper_ingot"),
            ],
            "ae2:energy_acceptor",
            1,
        ),
        (
            "network/blocks/energy_energy_cell.json",
            &["aba", "bcb", "aba"],
            &[
                ("a", "ae2:certus_quartz_crystal"),
                ("b", "minecraft:redstone"),
                ("c", "ae2:quartz_glass"),
            ],
            "ae2:energy_cell",
            1,
        ),
        (
            "network/blocks/energy_dense_energy_cell.json",
            &["aaa", "aba", "aaa"],
            &[("a", "ae2:energy_cell"), ("b", "ae2:calculation_processor")],
            "ae2:dense_energy_cell",
            1,
        ),
        (
            "network/blocks/storage_drive.json",
            &["aba", "cdc", "aba"],
            &[
                ("a", "minecraft:iron_ingot"),
                ("b", "ae2:engineering_processor"),
                ("c", "ae2:fluix_glass_cable"),
                ("d", "minecraft:chest"),
            ],
            "ae2:drive",
            1,
        ),
        (
            "network/blocks/storage_chest.json",
            &["aba", "c c", "ddd"],
            &[
                ("a", "ae2:quartz_glass"),
                ("b", "ae2:terminal"),
                ("c", "ae2:fluix_glass_cable"),
                ("d", "minecraft:iron_ingot"),
            ],
            "ae2:me_chest",
            1,
        ),
        (
            "network/blocks/inscriber.json",
            &["aba", "c a", "aba"],
            &[
                ("a", "minecraft:iron_ingot"),
                ("b", "minecraft:sticky_piston"),
                ("c", "minecraft:copper_ingot"),
            ],
            "ae2:inscriber",
            1,
        ),
        (
            "network/blocks/crystal_processing_charger.json",
            &["aba", "a  ", "aba"],
            &[("a", "minecraft:iron_ingot"), ("b", "minecraft:copper_ingot")],
            "ae2:charger",
            1,
        ),
        (
            "network/blocks/interfaces_interface.json",
            &["aaa", "b c", "aaa"],
            &[
                ("a", "minecraft:iron_ingot"),
                ("b", "ae2:annihilation_core"),
                ("c", "ae2:formation_core"),
            ],
            "ae2:interface",
            1,
        ),
        (
            "network/blocks/pattern_providers_interface.json",
            &["aba", "c d", "aba"],
            &[
                ("a", "minecraft:iron_ingot"),
                ("b", "minecraft:crafting_table"),
                ("c", "ae2:annihilation_core"),
                ("d", "ae2:formation_core"),
            ],
            "ae2:pattern_provider",
            1,
        ),
        (
            "network/blocks/crystal_processing_quartz_growth_accelerator.json",
            &["aba", "cdc", "aba"],
            &[
                ("a", "minecraft:iron_ingot"),
                ("b", "ae2:fluix_glass_cable"),
                ("c", "ae2:quartz_glass"),
                ("d", "ae2:fluix_block"),
            ],
            "ae2:growth_accelerator",
            1,
        ),
        (
            "network/blocks/molecular_assembler.json",
            &["aba", "cde", "aba"],
            &[
                ("a", "minecraft:iron_ingot"),
                ("b", "ae2:quartz_glass"),
                ("c", "ae2:annihilation_core"),
                ("d", "minecraft:crafting_table"),
                ("e", "ae2:formation_core"),
            ],
            "ae2:molecular_assembler",
            1,
        ),
        (
            "network/blocks/spatial_io_port.json",
            &["aaa", "bcb", "ded"],
            &[
                ("a", "minecraft:glass"),
                ("b", "ae2:fluix_glass_cable"),
                ("c", "ae2:io_port"),
                ("d", "minecraft:iron_ingot"),
                ("e", "ae2:engineering_processor"),
            ],
            "ae2:spatial_io_port",
            1,
        ),
        (
            "network/parts/panels_semi_dark_monitor.json",
            &[" ab", "cda", " ab"],
            &[
                ("a", "minecraft:redstone"),
                ("b", "minecraft:glowstone_dust"),
                ("c", "minecraft:iron_ingot"),
                ("d", "ae2:quartz_glass"),
            ],
            "ae2:semi_dark_monitor",
            1,
        ),
        (
            "network/cells/item_cell_housing.json",
            &["aba", "b b", "ccc"],
            &[
                ("a", "ae2:quartz_glass"),
                ("b", "minecraft:redstone"),
                ("c", "minecraft:iron_ingot"),
            ],
            "ae2:item_cell_housing",
            1,
        ),
        (
            "decorative/quartz_glass.json",
            &["aba", "bab", "aba"],
            &[("a", "ae2:certus_quartz_dust"), ("b", "minecraft:glass")],
            "ae2:quartz_glass",
            4,
        ),
    ];
    for &(rel, pattern, keys, out, count) in cleanroom_shaped {
        files.insert(
            format!("data/ae2/recipe/{rel}"),
            serde_json::to_vec_pretty(&mc26_3_shaped_recipe("misc", pattern, keys, out, count))
                .map_err(|e| e.to_string())?,
        );
    }

    let cleanroom_shapeless: &[(&str, &[&str], &str, u32)] = &[
        (
            "network/cables/covered_fluix.json",
            &["ae2:fluix_glass_cable", "minecraft:white_wool"],
            "ae2:fluix_covered_cable",
            1,
        ),
        (
            "network/cables/smart_fluix.json",
            &["ae2:fluix_covered_cable", "minecraft:redstone", "minecraft:glowstone_dust"],
            "ae2:fluix_smart_cable",
            1,
        ),
        (
            "network/cables/dense_covered_fluix.json",
            &[
                "ae2:fluix_covered_cable",
                "ae2:fluix_covered_cable",
                "ae2:fluix_covered_cable",
                "ae2:fluix_covered_cable",
            ],
            "ae2:fluix_covered_dense_cable",
            1,
        ),
        (
            "network/cables/dense_smart_fluix.json",
            &[
                "ae2:fluix_smart_cable",
                "ae2:fluix_smart_cable",
                "ae2:fluix_smart_cable",
                "ae2:fluix_smart_cable",
            ],
            "ae2:fluix_smart_dense_cable",
            1,
        ),
        (
            "network/parts/terminals.json",
            &[
                "ae2:semi_dark_monitor",
                "ae2:formation_core",
                "ae2:annihilation_core",
                "ae2:logic_processor",
            ],
            "ae2:terminal",
            1,
        ),
        (
            "network/parts/terminals_crafting.json",
            &["ae2:terminal", "minecraft:crafting_table", "ae2:calculation_processor"],
            "ae2:crafting_terminal",
            1,
        ),
        (
            "network/cells/item_storage_cell_1k.json",
            &["ae2:item_cell_housing", "ae2:cell_component_1k"],
            "ae2:item_storage_cell_1k",
            1,
        ),
    ];
    for &(rel, ingredients, out, count) in cleanroom_shapeless {
        files.insert(
            format!("data/ae2/recipe/{rel}"),
            serde_json::to_vec_pretty(&mc26_3_shapeless_recipe("misc", ingredients, out, count))
                .map_err(|e| e.to_string())?,
        );
    }
    install_classic_superset_recipes(files)?;

    let pickaxe_vals: Vec<String> = UPSTREAM_BLOCKS
        .iter()
        .chain(CLASSIC_BLOCKS.iter())
        .filter(|&&b| b != "tiny_tnt" && b != "paint")
        .map(|b| format!("ae2:{b}"))
        .collect();
    files.insert(
        "data/minecraft/tags/block/mineable/pickaxe.json".into(),
        serde_json::to_vec_pretty(&json!({ "replace": false, "values": pickaxe_vals }))
            .map_err(|e| e.to_string())?,
    );
    install_common_and_classic_tags(files)?;

    // Cleanroom 3D .nbt structure for Meteorite
    let mut legend = BTreeMap::new();
    legend.insert('S', (BlockMatcher::Exact(Identifier::unchecked("ae2:sky_stone_block")), None));
    legend.insert('C', (BlockMatcher::Exact(Identifier::unchecked("ae2:mysterious_cube")), None));
    let bp = StructureBlueprint::from_ascii_layers(
        Identifier::unchecked("ae2:meteorite"),
        'C',
        &legend,
        &[
            &["SSS", "SSS", "SSS"],
            &["SSS", "SCS", "SSS"],
            &["SSS", "SSS", "SSS"],
        ],
        false,
    )?;
    files.insert(
        "data/ae2/structure/meteorite.nbt".into(),
        encode_blueprint_to_structure_nbt(&bp)?,
    );

    Ok(())
}

fn merge_tag_values(
    files: &mut BTreeMap<String, Vec<u8>>,
    path: &str,
    entries: &[&str],
) -> Result<(), String> {
    let mut doc: Value = match files.get(path) {
        Some(raw) => serde_json::from_slice(raw).map_err(|e| format!("invalid tag `{path}`: {e}"))?,
        None => json!({ "replace": false, "values": [] }),
    };
    let obj = doc
        .as_object_mut()
        .ok_or_else(|| format!("tag `{path}` root is not a JSON object"))?;
    let arr = obj
        .entry("values")
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| format!("tag `{path}` `values` is not an array"))?;
    for &entry in entries {
        let already = arr.iter().any(|v| {
            v.as_str() == Some(entry)
                || v.as_object()
                    .and_then(|m| m.get("id"))
                    .and_then(Value::as_str)
                    == Some(entry)
        });
        if !already {
            arr.push(Value::String(entry.to_string()));
        }
    }
    files.insert(
        path.to_string(),
        serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?,
    );
    Ok(())
}

/// Installs NeoForge `#c:*` common item tags, classic `rv6` pure crystal tag entries,
/// vanilla MC 26.3 tool tags, and AE2 cable/knife/P2P attunement tags.
pub fn install_common_and_classic_tags(
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let common_tags: &[(&str, &[&str])] = &[
        (
            "data/c/tags/item/chests/wooden.json",
            &["minecraft:chest", "minecraft:trapped_chest"],
        ),
        ("data/c/tags/item/dusts/glowstone.json", &["minecraft:glowstone_dust"]),
        ("data/c/tags/item/dusts/redstone.json", &["minecraft:redstone"]),
        ("data/c/tags/item/ender_pearls.json", &["minecraft:ender_pearl"]),
        ("data/c/tags/item/gems/diamond.json", &["minecraft:diamond"]),
        (
            "data/c/tags/item/gems/quartz.json",
            &["minecraft:quartz", "ae2:pure_nether_quartz_crystal"],
        ),
        (
            "data/c/tags/item/gems/certus_quartz.json",
            &[
                "ae2:certus_quartz_crystal",
                "ae2:charged_certus_quartz_crystal",
                "ae2:pure_certus_quartz_crystal",
            ],
        ),
        (
            "data/c/tags/item/gems/fluix.json",
            &["ae2:fluix_crystal", "ae2:pure_fluix_crystal"],
        ),
        ("data/c/tags/item/glass_blocks/cheap.json", &["minecraft:glass"]),
        ("data/c/tags/item/ingots/copper.json", &["minecraft:copper_ingot"]),
        ("data/c/tags/item/ingots/gold.json", &["minecraft:gold_ingot"]),
        ("data/c/tags/item/ingots/iron.json", &["minecraft:iron_ingot"]),
        ("data/c/tags/item/rods/wooden.json", &["minecraft:stick"]),
    ];
    for &(path, vals) in common_tags {
        merge_tag_values(files, path, vals)?;
    }
    for color in AEColor::ALL {
        if color != AEColor::Transparent {
            let slug = color.slug();
            let path = format!("data/c/tags/item/dyes/{slug}.json");
            let dye = format!("minecraft:{slug}_dye");
            merge_tag_values(files, &path, &[dye.as_str()])?;
        }
    }

    let ae2_tags: &[(&str, &[&str])] = &[
        (
            "data/ae2/tags/item/all_certus_quartz.json",
            &[
                "#c:gems/certus_quartz",
                "ae2:charged_certus_quartz_crystal",
                "ae2:pure_certus_quartz_crystal",
            ],
        ),
        (
            "data/ae2/tags/item/all_fluix.json",
            &["ae2:fluix_crystal", "ae2:pure_fluix_crystal"],
        ),
        (
            "data/ae2/tags/item/all_nether_quartz.json",
            &["#c:gems/quartz", "ae2:pure_nether_quartz_crystal"],
        ),
        (
            "data/ae2/tags/item/all_quartz.json",
            &[
                "#c:gems/quartz",
                "#c:gems/certus_quartz",
                "ae2:charged_certus_quartz_crystal",
                "ae2:pure_certus_quartz_crystal",
                "ae2:pure_nether_quartz_crystal",
            ],
        ),
        (
            "data/ae2/tags/item/knife.json",
            &[
                "ae2:certus_quartz_cutting_knife",
                "ae2:nether_quartz_cutting_knife",
            ],
        ),
        (
            "data/ae2/tags/item/interface.json",
            &["ae2:cable_interface", "ae2:interface"],
        ),
        (
            "data/ae2/tags/item/p2p_attunements/fe_p2p_tunnel.json",
            &[
                "ae2:dense_energy_cell",
                "ae2:energy_acceptor",
                "ae2:energy_cell",
                "ae2:creative_energy_cell",
            ],
        ),
        (
            "data/ae2/tags/item/p2p_attunements/fluid_p2p_tunnel.json",
            &[
                "minecraft:bucket",
                "minecraft:milk_bucket",
                "minecraft:water_bucket",
                "minecraft:lava_bucket",
            ],
        ),
        (
            "data/ae2/tags/item/p2p_attunements/item_p2p_tunnel.json",
            &[
                "ae2:storage_bus",
                "ae2:export_bus",
                "ae2:import_bus",
                "minecraft:hopper",
                "minecraft:chest",
                "minecraft:trapped_chest",
                "#ae2:interface",
            ],
        ),
        (
            "data/ae2/tags/item/p2p_attunements/light_p2p_tunnel.json",
            &["minecraft:torch", "minecraft:glowstone"],
        ),
        (
            "data/ae2/tags/item/p2p_attunements/me_p2p_tunnel.json",
            &[
                "#ae2:covered_cable",
                "#ae2:covered_dense_cable",
                "#ae2:glass_cable",
                "#ae2:smart_cable",
                "#ae2:smart_dense_cable",
            ],
        ),
        (
            "data/ae2/tags/item/p2p_attunements/redstone_p2p_tunnel.json",
            &[
                "minecraft:redstone",
                "minecraft:repeater",
                "minecraft:redstone_lamp",
                "minecraft:comparator",
                "minecraft:daylight_detector",
                "minecraft:redstone_torch",
                "minecraft:redstone_block",
                "minecraft:lever",
            ],
        ),
        (
            "data/minecraft/tags/item/pickaxes.json",
            &[
                "ae2:certus_quartz_pickaxe",
                "ae2:nether_quartz_pickaxe",
                "ae2:fluix_pickaxe",
            ],
        ),
        (
            "data/minecraft/tags/item/axes.json",
            &[
                "ae2:certus_quartz_axe",
                "ae2:nether_quartz_axe",
                "ae2:fluix_axe",
            ],
        ),
        (
            "data/minecraft/tags/item/shovels.json",
            &[
                "ae2:certus_quartz_shovel",
                "ae2:nether_quartz_shovel",
                "ae2:fluix_shovel",
            ],
        ),
        (
            "data/minecraft/tags/item/hoes.json",
            &[
                "ae2:certus_quartz_hoe",
                "ae2:nether_quartz_hoe",
                "ae2:fluix_hoe",
            ],
        ),
        (
            "data/minecraft/tags/item/swords.json",
            &[
                "ae2:certus_quartz_sword",
                "ae2:nether_quartz_sword",
                "ae2:fluix_sword",
            ],
        ),
    ];
    for &(path, vals) in ae2_tags {
        merge_tag_values(files, path, vals)?;
    }

    for family in CABLE_FAMILIES {
        let cable_ids: Vec<String> = AEColor::ALL
            .iter()
            .map(|c| format!("ae2:{}_{family}", c.slug()))
            .collect();
        let refs: Vec<&str> = cable_ids.iter().map(String::as_str).collect();
        merge_tag_values(files, &format!("data/ae2/tags/item/{family}.json"), &refs)?;
    }

    Ok(())
}

/// Installs the classic rv6 superset recipes under `data/ae2/recipe/classic/*.json` without overwriting existing entries.
pub fn install_classic_superset_recipes(
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let classic_shaped: &[(&str, &[&str], &[(&str, &str)], &str, u32)] = &[
        (
            "classic/grindstone.json",
            &["aba", "cbc", "cbc"],
            &[
                ("a", "minecraft:stone"),
                ("b", "ae2:certus_quartz_crystal"),
                ("c", "minecraft:cobblestone"),
            ],
            "ae2:grindstone",
            1,
        ),
        (
            "classic/security_station.json",
            &["aba", "cdc", "aea"],
            &[
                ("a", "minecraft:iron_ingot"),
                ("b", "ae2:me_chest"),
                ("c", "ae2:fluix_glass_cable"),
                ("d", "ae2:cell_component_16k"),
                ("e", "ae2:engineering_processor"),
            ],
            "ae2:security_station",
            1,
        ),
        (
            "classic/biometric_card.json",
            &["aba", " c "],
            &[
                ("a", "minecraft:iron_ingot"),
                ("b", "ae2:engineering_processor"),
                ("c", "minecraft:redstone"),
            ],
            "ae2:biometric_card",
            1,
        ),
    ];
    for &(rel, pattern, keys, out, count) in classic_shaped {
        let key = format!("data/ae2/recipe/{rel}");
        if !files.contains_key(&key) {
            files.insert(
                key,
                serde_json::to_vec_pretty(&mc26_3_shaped_recipe("misc", pattern, keys, out, count))
                    .map_err(|e| e.to_string())?,
            );
        }
    }

    let classic_shapeless: &[(&str, &[&str], &str, u32)] = &[
        (
            "classic/certus_crystal_seed.json",
            &["ae2:certus_quartz_dust", "minecraft:sand"],
            "ae2:certus_crystal_seed",
            2,
        ),
        (
            "classic/nether_crystal_seed.json",
            &["minecraft:quartz", "minecraft:sand"],
            "ae2:nether_crystal_seed",
            2,
        ),
        (
            "classic/fluix_crystal_seed.json",
            &["ae2:fluix_dust", "minecraft:sand"],
            "ae2:fluix_crystal_seed",
            2,
        ),
    ];
    for &(rel, ingredients, out, count) in classic_shapeless {
        let key = format!("data/ae2/recipe/{rel}");
        if !files.contains_key(&key) {
            files.insert(
                key,
                serde_json::to_vec_pretty(&mc26_3_shapeless_recipe(
                    "misc",
                    ingredients,
                    out,
                    count,
                ))
                .map_err(|e| e.to_string())?,
            );
        }
    }

    Ok(())
}

fn title_case(slug: &str) -> String {
    slug.split('_')
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
