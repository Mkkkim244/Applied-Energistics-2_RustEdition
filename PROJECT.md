# Project: Applied-Energistics-2_RustEdition 1:1 Gameplay & Texture Plan

> **Planning Status**: Architectural specification & execution blueprint ready for M1 implementation.  
> **Target Engine**: `horizon-rust/horizon` Nightly `9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0` (`nightly-2026-11-13-9f42064`, MC `26.3`, `NATIVE_HOOKS_API = 415`, Content API `0.2`, Mixins `e59da9094f0c2fdda6c627fe9eff22dec6a906f0`).  
> **Foundation Dependency**: Read-only sibling crate `mk-acl-domain v0.1.1` (`Mkkkim244/mk-acl`, git tag `v0.1.1` — **DO NOT MODIFY `mk-acl` source** during AE2 phase except strictly backward-compatible `v0.1.2` optional proposals documented in [ARCHITECTURE_ANALYSIS.md](./docs/ARCHITECTURE_ANALYSIS.md)).  
> **Primary Upstream Reference**: `AppliedEnergistics/Applied-Energistics-2` commit `e7103ceccb3bcc75e9af6ad66fa83d683f811c4c` (native MC `26.3`), cross-checked with `1.21.1` (`67d2a9b081e1b464da8431fbfd48b11a7a36eb92`) and classic `rv6-1.12` (`5554ba903e74c2980b2e395c78555b40fc379e80`).

---

## Architecture

`Applied-Energistics-2_RustEdition` (`ae2`) is a zero-injection Horizon `9f42064` Rust refactoring of Applied Energistics 2 built as Mod #3 atop `mk-acl v0.1.1` alongside `AstralSorcery-NeoForge-RustEdition` (Mod #1) and `Botania-RustEdition` (Mod #2).

### 4-Layer Topology & Data Flow

1. **Layer 1 — Pure Rust Domain Layer (`crates/mk-ae2-domain/`)**:
   - Zero `horizon-client` dependency; deterministic sub-second `cargo test --workspace` execution.
   - **CRITICAL `.hnmod` STAGING INVARIANT** (matching `Botania-RustEdition`): `xtask/src/package.rs` copies `crates/mk-ae2-domain/src/*.rs` **non-recursively** into `mods/ae2_native/api/src/domain/` (or staged build output) and rewrites `src/lib.rs` line 9 (`pub use mk_acl_domain as acl;` → `pub use mk_acl::domain as acl;`). Therefore:
     - All domain modules MUST remain **flat `*.rs` files** directly under `crates/mk-ae2-domain/src/` (no subdirectories).
     - Every domain file MUST import ACL via `super::acl::...` and siblings via `super::<mod>::...` — **NEVER** `crate::...` or `mk_acl_domain::...` (except `src/lib.rs` line 9).
   - `contracts.rs` defines deterministic read snapshots (`Ae2WorldQuery`, `AdjacentInventorySnapshot`, `AdjacentFluidSnapshot`, `PlayerSnapshot`, `RedstoneSignalState`, `MockAe2World`) and exhaustive command/effect enums (`Ae2Effect`) so all ME networks, autocrafting trees, spatial swaps, and machines remain 100% testable without Horizon runtime.
   - `world_state.rs` owns dimension-keyed `Ae2UniverseState` (`BTreeMap<DimensionId, Ae2DimensionState>`), `Serialize`/`Deserialize` persistence codecs, `/reload` recipe/tag/config registries, and `tick_dimension(...) -> Vec<Ae2Effect>`.

2. **Layer 2 — Dual-Mode Datapack, Texture, Screen, GuideME & Packaging Pipeline (`xtask/` + `tools/`)**:
   - Generates Horizon `9f42064` Content API `0.2` & MC `26.3` compliant `ae2.hmod` and zero-injection `ae2.hnmod`.
   - Enforces strict `#[serde(deny_unknown_fields)]` schema validation (`horizon_schema.rs` + `package.rs` validator).
   - **Default Mode (`upstream-sync`)**: Shallow `git sparse-checkout` of `AppliedEnergistics/Applied-Energistics-2` (`e7103ceccb3bcc75e9af6ad66fa83d683f811c4c` + optional `rv6-1.12` `5554ba90`) into `.cache/upstream/ae2/`. Preserves byte-for-byte **all `615` `assets/ae2/textures/**/*.png` textures, `41` `.png.mcmeta` animations/sprites, `551` JSON models, `364` `assets/ae2/items/*.json` descriptors, `54` `assets/ae2/screens/*.json` UI stylesheets, `556` recipes, `101` loot tables, `85` tags, `19` lang files, `guide_click.ogg`, and `295` `guidebook/` Markdown + `.snbt` assembly files**, normalizing `ae2:cable_bus` standalone subpart models, `meteorite` terrain adaptation structures, and compiling `guidebook/` into `mk_acl::knowledge` assets.
   - **Fallback Mode (`cleanroom`)**: Pure-Rust offline procedural synthesizer generating full AE2 Certus/Fluix/Sky-Stone/Cable/Screen/Item textures, `.mcmeta` animations, ASCII `.nbt` structures, bilingual `en_us`/`zh_cn` lang files, and complete survival recipes for zero-network CI.
   - **Verification Gate (`tools/verify_upstream_art.py`)**: Checks SHA-256 digests of every shipped `.png`, `.png.mcmeta`, `screens/*.json`, model texture chain, recipe reference, and `GuideME` entry against the pinned upstream Git objects.

3. **Layer 3 — Horizon Engine Runtime Bridge (`mods/ae2_native/`)**:
   - Excluded from root `Cargo.toml` workspace (depends on `horizon-client@9f42064`); **strictly zero `[[injection]]`**, zero `[[crate]]`, zero `[[shader_asset]]`; `toml = "1"` matching Horizon's `Cargo.lock`.
   - Implements real `Hooks` + `RenderHooks` (`wgpu 30.0.1` pipelines with full `@vertex` + `@fragment` WGSL shaders in `mods/ae2_native/api/data/shaders/*.wgsl` per `Bundle::read` `in_data` allowlist).
   - Handles `ae2:cable_bus` sub-voxel raycasting, `Hooks::standalone_models` + `Hooks::block_entity_submit` multipart/facade/monitor rendering, `Fluix Researcher` villager AI/trades via `wandering_trader` template + `register_goals`, declarative `screens/*.json` terminal screens, `GuideME` UI + `Host::draw_scene`, and `SpatialPlotManager` dual-backend teleport/swap execution.

4. **Layer 4 — Independent E2E & Adversarial Test Track (`e2e/`)**:
   - Standalone Cargo package (`[workspace]` in `e2e/Cargo.toml`) covering Tiers 1–4 opaque-box tests (including 1:1 ports of all `32` upstream `appeng.server.testplots/*.java` scenarios) and Tier 5 white-box adversarial hardening (duplication prevention, chunk-unload channel recalculation, crafting deadlock/overflow, P2P recursion loops, spatial rollback).

---

## Code Layout & Exclusive File Ownership

| Path / Directory | Owner Milestone | Purpose |
| :--- | :---: | :--- |
| `crates/mk-acl-contract/**` | M1 | Offline contract mirror matching `Mkkkim244/mk-acl` `v0.1.1` (auto-overridden by `[patch]` during integration) |
| `crates/mk-ae2-domain/src/contracts.rs` | M1 | `Facing`, `AEColor` (17 colors + RGB variants), `DeterministicRng`, `Ae2WorldQuery`, `MockAe2World`, `Ae2Effect`, `ChannelMode`, `CrystalGrowthMode` |
| `crates/mk-ae2-domain/src/lib.rs` | M1 (stubs) → M6 | Module exports & ACL anchor (`line 9: pub use mk_acl_domain as acl;` IMMUTABLE) |
| `crates/mk-ae2-domain/src/{grid_graph,channels,energy_grid,sleep_scheduler}.rs`, `tests/network_channels_energy.rs` | M2 | Incremental `GridGraph`, Tarjan bridge split/merge, BFS + Max-Flow channel router (`default`/`x2`/`x4`/`infinite`), `EnergyGrid` (`1 AE = 2 FE`), `SleepableTickQueue`, Controller, Energy Cell, Acceptor, CRG, Vibration Chamber |
| `crates/mk-ae2-domain/src/{storage_cells,buses_planes,p2p_qnb}.rs`, `tests/storage_buses_p2p.rs` | M3 | `AEKey`/`KeyCounter` `u128` ledger, Drive, ME Chest, `1k..256k` Item/Fluid/Portable/View/Creative Cells, 9 Upgrade Cards, Cell Workbench, IO Port, Condenser, Import/Export/Storage Bus (`IndexedStoragePort`), Level/Energy Emitters, Annihilation/Formation Planes, 6 P2P Tunnels, Memory Card, QNB |
| `crates/mk-ae2-domain/src/{pattern_encoder,autocrafting_dag,crafting_cpu}.rs`, `tests/autocrafting_patterns.rs` | M4 | Crafting/Processing/Smithing/Stonecutting pattern codecs, Pattern Encoding/Access Terminals, Crafting CPU multiblock validation, recursive DAG `CraftingCalculation` solver + live `ExecutingJob` + `MolecularAssembler` + `PatternProvider` (`PatternCraftable`) |
| `crates/mk-ae2-domain/src/{machines_world,spatial_io,tools_wireless,classic_superset,addon_spi}.rs`, `tests/machines_spatial_tools.rs` | M5 | Inscriber, Charger, Growth Accelerator, Budding Certus growth, Entropy/Transform/Matter Cannon recipes, Dual-Backend Spatial IO (`Pylon`/`IO Port`/`Anchor`), Meteorite Placer + Compass solver, `FluixResearcher` trades, Tiny TNT, Powered Tools, Wireless Terminals (`mk_acl::accessories`), Classic `1.12` superset (`PureSeeds`, `Grindstone`, `SecurityStation`), `addon_spi` |
| `crates/mk-ae2-domain/src/{world_state,native_bridge}.rs`, `tests/ae2_domain.rs`, `tests/universe_bridge.rs` | M6 | Per-`DimensionId` `Ae2UniverseState`, NBT/Attachment persistence, `/reload` recipe/tag/config loaders, `CableBusState` subpart mutation router, UI view-model + `IncrementalUpdateHelper` packet builders |
| `xtask/src/{horizon_schema,package,main}.rs` | M1 | Horizon `9f42064` API `0.2` strict schema (`deny_unknown_fields`), ZIP UTF-8 packaging, flat `domain` staging rewriter, `.hmod`/`.hnmod` validator |
| `xtask/src/{upstream_sync,cleanroom_gen,guideme_compiler,screen_pack}.rs`, `xtask/tests/*.rs` | M1 → M6 | Mode A (`upstream-sync` `e7103cec` + `rv6` + MC `26.3` validation + `GuideME` compiler + `54` screen packs + CTM/subpart model exporter) & Mode B (`cleanroom` offline generator) |
| `tools/verify_upstream_art.py` | M1 → M7 | Automated SHA-256 texture/animation/model/screen/recipe/GuideME verifier against pinned Git objects |
| `mods/ae2_native/**` | M6 | Horizon `9f42064` `Hooks` + `RenderHooks`, `cable_raycast.rs`, `cable_render.rs`, `screen_renderer.rs`, `guideme_ui.rs`, `spatial_ops.rs`, `meteorite_gen.rs`, `villager_fluix.rs`, `api/data/shaders/*.wgsl` |
| `e2e/**` | E2E Track → M7 | Independent 5-tier E2E suite mirroring all `32` upstream `appeng.server.testplots` + cross-mod Botania/Astral integration |

---

## Feature Inventory (36 Features, 0 Unassigned)

| # | Feature | Description | Milestone | Source |
| :-: | :--- | :--- | :---: | :--- |
| 1 | Domain Contracts & Flat Staging Foundation | `contracts.rs` (`AEColor` 17-color RGB table, `Facing`, `DeterministicRng`, `Ae2WorldQuery`, `MockAe2World`, `Ae2Effect`), `lib.rs` ACL anchor | M1 | Architecture |
| 2 | Horizon `9f42064` Schema & Strict Packager | `horizon_schema.rs`, strict `package.rs` (`deny_unknown_fields`, flat `domain/*.rs` staging, namespace fence, ZIP UTF-8, `in_data` shader check) | M1 | Horizon `docs/mods.md` |
| 3 | Upstream Sync & Art Verification Harness | Shallow sparse-checkout of `e7103cec` (`26.3`) + `67d2a9b0` (`1.21.1`) + `5554ba90` (`rv6`), `tools/verify_upstream_art.py` SHA-256 digest gate | M1 / M6 | User Request + `verify_upstream_art.py` |
| 4 | Offline Cleanroom Asset & Texture Fallback | `--mode cleanroom` procedural PNG/mcmeta synthesizer, ASCII `.nbt` structures, full offline JSON registries & bilingual lang files | M1 / M6 | Sibling `Botania` / `Astral` pattern |
| 5 | Incremental ME Grid Graph & Topology | `GridGraph` node/edge registry, Tarjan bridge detection for $O(1)$ local split/merge, node lifecycle events, Network Tool / Status snapshots | M2 | `appeng.me.*` |
| 6 | Channel Allocation Router & 4-Mode Config | Ad-hoc (8-ch without Controller) + Multi-Controller (`32`-ch/face, `7×7×7` max, cross-axis rule) BFS + Max-Flow solver; `default` / `x2` / `x4` / `infinite` config | M2 | `PathingService`, `ChannelTests` |
| 7 | AE Energy Grid & Power Blocks | `1 AE = 2 FE` (`2 AE = 1 EU` via `mk_acl`), `EnergyAcceptor` (block + part), `EnergyCell` (`200k`), `DenseEnergyCell` (`1.6M`), `CreativeEnergyCell`, `CrystalResonanceGenerator`, `VibrationChamber` | M2 | `EnergyService`, `AEBlocks` |
| 8 | Sleepable Tick Scheduler | Min-heap `SleepableTickQueue` (`TickRateModulation`: `IDLE`/`SLEEP`/`URGENT`/`SLOWER`/`FASTER`/`SAME`) + `mk_acl::tick_guard` integration | M2 | `TickManagerService` |
| 9 | Cable Bus 6-Way Subparts & Mechanics | `ae2:cable_bus` host holding center cable + 6 directional parts + 6 `Facade`s; `Glass`/`Covered`/`Smart`/`Dense Covered`/`Dense Smart` (17 colors), `Quartz Fiber` (power-only), `Toggle Bus` & `Inverted Toggle Bus`, `Cable Anchor`, `Illuminated Panels` (3 tints) | M2 / M6 | `AEParts.java`, `CableBusBlock` |
| 10 | `u128` AEKey Ledger & Cell Storage System | `AEKey` (`Item`/`Fluid`/`Energy`/`Arcane` via `mk_acl`), `KeyCounter` transaction rollback, `BasicStorageCell` (`1k`–`256k` Item & Fluid, `63`/`18` types), `PortableCellItem`, `CreativeCellItem`, `ViewCellItem`, bytes-per-type math | M3 | `AEKey`, `BasicStorageCell` |
| 11 | Storage Hardware & 9 Upgrade Cards | `Drive` (10 slots), `ME Chest` (1 slot + built-in terminal + Fluid Tank), `Cell Workbench` (partitioning & copy), `IO Port` (cell↔network bulk transfer), `Matter Condenser` (Trash / Matter Ball `256` / Singularity `256,000`), all 9 upgrade cards (`Redstone`, `Capacity`, `Overflow Destruction/Void`, `Fuzzy`, `Acceleration`, `Inverter`, `Crafting`, `Equal Distribution`, `Energy`) | M3 | `AEBlocks`, `AEItems`, `IOPortTestPlots` |
| 12 | Storage/IO Buses, Planes & Level Emitters | `Import Bus`, `Export Bus` (incl. `Crafting Card` on-demand emit), `Storage Bus` (priority, partition, filter, anti-recursion token, `mk_acl::automation::IndexedStoragePort` bridge), `Storage Level Emitter`, `Energy Level Emitter`, `Annihilation Plane` (enchantable Fortune/Silk Touch + blacklisted tags), `Formation Plane` (place block / drop item / fluid) | M3 | `AEParts`, `AnnihilationPlaneTests` |
| 13 | P2P Tunnels, Memory Card & Quantum Bridge | `Memory Card` settings copy/paste & P2P frequency linking; 6 P2P Tunnels (`ME`, `Redstone`, `Item`, `Fluid`, `FE`, `Light`) + attunement item tags; `Quantum Ring` (8-block ring) + `Quantum Link Chamber` (`Quantum Entangled Singularity` pair, cross-dimension power tax) | M3 | `P2PTestPlots`, `QnbTestPlots`, `MemoryCardTestPlots` |
| 14 | ME Interface & Pattern Encoding Formats | `ME Interface` (block + part, 9 stocked requests + 9 storage slots, bidirectional subnet pass-through); `Blank Pattern` + `Crafting`/`Processing`/`Smithing Table`/`Stonecutting` patterns; `Pattern Encoding Terminal` + `Pattern Access Terminal` | M4 | `InterfaceTestPlots`, `AEItems` |
| 15 | Autocrafting Solver & CPU Multiblock | Crafting CPU cuboid validator (`1k..256k Crafting Storage`, `Crafting Accelerator`, `Crafting Unit`, `Crafting Monitor`); immutable snapshot recursive DAG `CraftingCalculation` (cycle detection, `substitute`, partial-stock fallback, byte cost calculation) & live `ExecutingJob` | M4 | `AutoCraftingTestPlots`, `appeng.crafting.*` |
| 16 | Molecular Assembler & Pattern Provider | `Pattern Provider` (block + part, blocking mode, lock crafting modes: `redstone`/`until_primary`/`until_all`, `round_robin`, push to vanilla/modded containers & `mk_acl::automation::PatternCraftable` zero-drop dispatch); `Molecular Assembler` (auto-craft & pattern-provider neighbor crafting with up to 5 Speed Cards) | M4 | `PatternProviderPlots`, `PatternProviderLockModePlots` |
| 17 | Inscriber, Charger & Budding Crystal Loop | `Inscriber` (5-sided automation, 4 Silicon/Logic/Calc/Eng Presses + Name Press, `inscribe`/`press` modes), `Charger` (power items/Certus + Crank attachable), `Growth Accelerator` (powered + adjacent boost), 4-stage `Budding Certus Quartz` (`Flawless`→`Flawed`→`Chipped`→`Damaged`) + 4 `Bud/Cluster` stages | M5 | `InscriberTestPlots`, `AEBlocks` |
| 18 | In-World Transform, Entropy & Matter Cannon Data | `ae2:transform` (fluid/explosion in-world item recipes: Fluix Crystal, Certus Dust→Crystal, Quantum Entangled Singularity), `ae2:entropy` (`heat`/`cool` world block state transformations), `ae2:matter_cannon` ammo weights & projectile damage | M5 | `appeng.recipes.*` |
| 19 | Dual-Backend Spatial IO & Spatial Anchor | `Spatial Pylon` (efficiency curve), `Spatial IO Port` (`2³`/`16³`/`128³` Spatial Cells, atomic region + `ModBlockEntity` + entity teleport swap, `ae2:blacklisted/spatial` protection, `SpatialPlotManager` isolated vault + optional custom dimension), `Spatial Anchor` (`ChunkTicketOps` auto chunk loader) | M5 | `SpatialTestPlots` |
| 20 | Meteorite Worldgen, Compass, Tiny TNT & Villager | Deterministic `MeteoritePlacer` (`CraterType`, `Fallout` modes, Sky Stone dome, `Mysterious Cube`, Budding Certus core, loot chest), `Meteorite Compass` dynamic needle (`Hooks::item_model_property`), `Tiny TNT` (`ae2:tiny_tnt_primed` low-blast drop-preserving), `Fluix Researcher` villager profession (5 trade levels, POI `ae2:charger`) | M5 / M6 | `worldgen/meteorite/**`, `InitVillager.java` |
| 21 | Powered Tools, Quartz Tools & Wireless Access | `Certus/Nether Quartz` & `Fluix` tools/swords/Smithing Template, `Quartz Wrench`, `Quartz Cutting Knife` (Name Press), `Entropy Manipulator`, `Matter Cannon` (`ae2:matter_cannon` damage) + 17 `Paint Ball`/`Lumen Paint Ball` + `Paint Splotches`, `Color Applicator`, `Charged Staff`; `Wireless Access Point` (`Wireless Booster` nonlinear range & energy curve), `Wireless Terminal` & `Wireless Crafting Terminal` (`mk_acl::accessories` Curio slot parity) | M5 / M6 | `AEItems`, `curios/tags/item/curio.json` |
| 22 | Classic `rv6-1.12` Superset (Hot-Configurable) | Optional server toggles: `crystal_growth_mode` (`budding` \| `classic_seeds` \| `hybrid` with Pure Certus/Nether/Fluix Seeds), `enable_classic_grindstone` (`Quartz Grindstone` + `Wooden Crank` ore doubling), `enable_classic_security_station` (`Security Terminal` + `Biometric Card` permissions) | M5 | `rv6-1.12` (`5554ba90`) |
| 23 | Addon SPI (`addon_spi.rs`) | Public traits/registries for `CustomAeKeyChannel`, `CustomCellHandler`, `CustomPartBehavior`, `ExtendedMachineDriver`, `WirelessTerminalExtension`, `CraftingSolverHook` (for `ExtendedAE`, `MEGA Cells`, `Applied Botanics`, `AppliedFlux`) | M5 | Ecosystem |
| 24 | Dimension Universe State & Native Bridge | `world_state.rs` + `native_bridge.rs`: multi-dimension `Ae2UniverseState`, NBT/Attachment serialization, `/reload` JSON recipe loaders, `IncrementalUpdateHelper` virtual terminal delta sync | M6 | `ae2_native` bridge |
| 25 | Horizon `9f42064` Server Hooks Integration | `Hooks`: `server_tick`, `block_use`, `destroy_block`, `neighbor_changed`, `block_entity_*`, `block_entity_fluids`, `item_use`, `player_chat`, `add_server_reload_listeners`, `ChunkTicketOps`, `may_build` | M6 | Horizon `9f42064` |
| 26 | CableBus Multipart Render & Sub-Voxel Raycast | `cable_raycast.rs` + `cable_render.rs`: 1,024-state collision/light, `Hooks::standalone_models`, `Hooks::block_entity_submit` 17-color `AEColor` tint, channel pips (`draw.light`), `world_quad` Facades & Monitor 3D item/count | M6 | `cablebus/*` |
| 27 | Connected Textures (CTM) & Block Entity Animations | `Controller` 3-axis conflict/booting/online CTM, `Crafting Unit/Storage/Accelerator/Monitor` formed cuboid CTM, `Spatial Pylon` line CTM, `Quartz Glass`, `Drive` 10-slot LEDs, `Inscriber` press travel, `Charger` levitating item, `Crank` spin, `Sky Stone Chest` lid, `Sky Stone Tank` fluid render | M6 | `block/*`, `mcmeta` (41) |
| 28 | WGSL Shaders (`api/data/shaders/*.wgsl`) | Full `@vertex` + `@fragment` `wgpu 30.0.1` WGSL shaders for ME Controller RGB pulsing emissives, Quantum Link energy sphere distortion, Spatial Pylon shimmer, Formation/Annihilation Plane & Charged Certus glow | M6 | Horizon `wgpu 30.0.1` |
| 29 | Declarative `54`-Screen UI & Virtual `u128` Menus | `screen_renderer.rs`: faithful layout parser/renderer for all `54` `assets/ae2/screens/*.json` files + `38` `guis/*.png` + `11` `gui/sprites/*.png` (nine-slice buttons, scrollbar, terminal grid, crafting tree preview, `CraftConfirm`, `CraftingCPU`, `NetworkStatus`, `QuartzKnife`) | M6 | `assets/ae2/screens/**` |
| 30 | GuideME Compiler & In-Game ME Guidebook (`mk_acl::knowledge`) | Compile `295` `guidebook/` Markdown + `.snbt` 3D scenes into `mk_acl::knowledge` JSON + `.nbt`, supporting `ae2:guide` item, `guide_click.ogg`, `Host::draw_scene` 3D cable/controller previews & `G` key / recipe lookups | M4 / M6 | `guidebook/**`, `GuidebookPlot` |
| 31 | Creative Tabs (`main` + `facades`) & Item Model Properties | Exact ordering of `AECreativeTabIds.MAIN` & `AECreativeTabIds.FACADES` + `Hooks::item_model_property` (`MeteoriteCompass` angle, `EnergyCell` charge, `StorageCell` fullness LED, `Pattern` encoded icon, `ColorApplicator` active color) | M6 | `AECreativeTabIds`, `items/*.json` |
| 32 | Cross-Mod Integration (`mk_acl` & Siblings) | Live verification: AE2 `StorageBus` ↔ Botania `Corporea` (`IndexedStoragePort`), AE2 `PatternProvider` ↔ Botania/Astral altars (`PatternCraftable`), `EnergyAcceptor` ↔ Mana Fluxfield (`FE`), Astral `Horologium`/Torcherino ↔ AE2 (`TickGuard`), AE2 `CrystalResonanceGenerator` & AE2 accessories (`mk_acl::accessories`) | M6 / M7 | `mk-acl v0.1.1` |
| 33 | 5-Tier E2E Harness & 32 Upstream `testplots` Parity | Independent `e2e/` workspace mirroring all `32` `appeng.server.testplots/*.java` cases + Tier 1–4 scenarios + Tier 5 white-box adversarial fuzzing/race checks | M7 | `server/testplots/*` |
| 34 | `verify_upstream_art.py` & Dual-Client Visual Parity | `0` mismatched/missing PNGs out of `615`, `41/41` `.png.mcmeta`, `54/54` screens, `556/556` recipes, plus Java `26.3` vs Horizon `9f42064` screenshot comparison (`Terminal`, `Controller`, `CableBus`, `Drive`, `Guide`) | M7 | Parity Gate |

*(Features 35–36 reserve dedicated hardening passes in M7 for LAN/Dedicated Server multiplayer state synchronization & official vs patched Horizon `9f42064` dual-target regression verification.)*

---

## Milestones

| # | Name | Scope | Dependencies | Planned Status & Exit Gate |
| :-: | :--- | :--- | :---: | :--- |
| **M1** | Foundation Contracts, Schema & Upstream Art Pipeline | Features #1–#4: `mk-ae2-domain` flat stub contracts + `mk-acl-contract` + `xtask` (`horizon_schema.rs`, `package.rs`, `upstream_sync.rs`, `cleanroom_gen.rs`) + `tools/verify_upstream_art.py` | none | PLANNED — `cargo test --workspace` green; `cargo xtask verify` emits `ae2.hmod` passing `verify_upstream_art.py` & `cargo horizon-mod check` |
| **M2** | ME Grid Core, Channels, Energy & CableBus Domain | Features #5–#9: `GridGraph`, Tarjan split/merge, 4-mode channel router, `EnergyGrid` (`1 AE = 2 FE`), `SleepableTickQueue`, `CableBusState` domain model | M1 | PLANNED — `< 50 µs` 1,000-node channel routing benchmark green; ad-hoc 8-ch, 32-ch controller, quartz fiber power isolation, toggle bus unit tests 100% pass |
| **M3** | `u128` Storage, Cells, Buses, Planes & P2P/QNB | Features #10–#13: `AEKey`/`KeyCounter`, Cells + Workbench + IO Port + Condenser, Buses/Planes/Emitters + `IndexedStoragePort`, 6 P2P tunnels, Memory Card, QNB | M2 | PLANNED — `< 5 µs` `O(1)` storage lookup; zero-dupe rollback tests; StorageBus ↔ mock `IndexedStoragePort` & QNB cross-dim tests pass |
| **M4** | Pattern Encoding, Crafting CPU & Recursive DAG Autocrafting | Features #14–#16 + GuideME compiler (#30): Pattern codecs, recursive DAG crafting tree, multi-CPU executor, Pattern Provider (`PatternCraftable`), Molecular Assembler | M3 | PLANNED — `< 200 µs` 50-depth crafting calculation; cyclic/partial/substitutes/blocking/lock-mode/Botania-altar `PatternCraftable` integration tests pass |
| **M5** | Machines, Spatial IO, Worldgen, Tools, Classic Superset & Addon SPI | Features #17–#23: Inscriber, Charger, Budding Quartz, Transform/Entropy/MatterCannon, Dual-Backend Spatial IO, Meteorites, Villager, Powered Tools, Wireless, Classic `1.12` toggles, `addon_spi` | M2, M3 | PLANNED — All machine recipes, Spatial `2³..128³` atomic swaps, Meteorite deterministic placement, & `addon_spi` sample drivers pass |
| **M6** | Universe Bridge, Horizon `9f42064` Native Hooks, CableBus/CTM/WGSL & `54`-Screen UI | Features #24–#32: `world_state.rs`, `native_bridge.rs`, `mods/ae2_native` (`Hooks` + `RenderHooks` + `.wgsl`), `cable_raycast`, `cable_render`, `screen_renderer`, `guideme_ui`, `mk_acl` runtime wiring | M4, M5 | PLANNED — `cargo xtask test-native --horizon .cache/horizon` passes with `0 [[injection]]`; CableBus, `screens/*.json`, `Drive`, `Controller`, `GuideME` verified in-client |
| **M7** | E2E 5-Tier Parity, 32 Upstream TestPlots, Art Audit & Multiplayer Hardening | Features #33–#36: Full `e2e/` (incl. `32` `testplots`), Tier 5 adversarial hardening, `verify_upstream_art.py` 100% gate, LAN & dedicated server persistence tests | M6 | PLANNED — `100%` `e2e/` pass, `0` art/recipe mismatches, LAN & `horizon-server` parity confirmed |

---

## Interface Contracts & Performance Guardrails

### 1. Domain Crate Staging Contract (`mk-ae2-domain` ↔ `xtask/src/package.rs` ↔ `mods/ae2_native`)
- `crates/mk-ae2-domain/src/lib.rs` line 9 MUST remain verbatim: `pub use mk_acl_domain as acl;`.
- All domain source files MUST stay **flat** under `crates/mk-ae2-domain/src/*.rs` (zero subdirectories).
- All imports inside `crates/mk-ae2-domain/src/*.rs` MUST use `super::acl::...` and `super::<sibling>::...` (NEVER `crate::...` or `mk_acl_domain::...`).

### 2. Release Performance Guardrails (`cargo test --release --workspace`)
- **1,000-node ME Grid channel allocation (Controllers + Dense + Smart + P2P)**: `< 50.0 µs / solve`
- **10,000-key ME Storage lookup / insertion / extraction (`u128` `KeyCounter`)**: `< 5.0 µs / op`
- **50-depth autocrafting DAG simulation (`CraftingCalculation`)**: `< 200.0 µs / simulation`
- **1,000 active ME machines/buses under `SleepableTickQueue` in one dimension**: `< 400.0 µs / tick`

### 3. Canonical IDs, Recipe Compatibility & Horizon `9f42064` Boundaries
- All AE2 blocks/items/parts/recipes/menus/entities/damage types preserve exact `ae2:*` IDs (`ae2:cable_bus`, `ae2:controller`, `ae2:tiny_tnt_primed`, `ae2:matter_cannon`, `ae2:fluix_researcher`, etc.).
- Custom recipe parsers accept MC `26.3` (`e7103cec`) AND `1.21.1` (`67d2a9b0`) JSON shapes transparently during `/reload`.
- `mods/ae2_native/horizon-mixin.toml`: strictly **zero `[[injection]]`**, zero `[[crate]]`, zero `[[shader_asset]]`, `[dependencies] mk_acl = "^0.1"`, `horizon_revision = "9f42064c11efe7ef3e5ed2baad7ddc2a3b36eea0"`.
- WGSL shaders live in `mods/ae2_native/api/data/shaders/*.wgsl` (`in_data` allowlist), loaded via `include_str!`, with full `@vertex` + `@fragment` `wgpu 30.0.1` entry points.
- **RwLock Non-Reentrancy Rule**: Never hold domain `RwLock` guards across `Host` calls that mutate world/entity/inventory state (prevents reentrant `neighbor_changed` / `block_entity_update_tag` deadlocks); receiverless hooks enqueue intents flushed during `server_tick` (`ServerTickPhase::ServerTickEnd`).
