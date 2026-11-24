//! Lightweight public AE2 Addon SPI (`addon_spi.rs`) for ecosystem mods (`Applied Mekanistics`,
//! `MEGA Cells`, `Ars Energistique`, `AE2WTLib`, and `Botania` integrations).
//!
//! All 6 traits require `Send + Sync` so external `.hnmod` mods can register adapters at startup
//! into [`Ae2AddonRegistry`] with zero reflection or dynamic bytecode instrumentation.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use super::acl::engine::{BlockPos, DimensionId, Identifier, ItemStack, PlayerId};
use super::contracts::Facing;
use super::pattern_encoder::EncodedPattern;
use super::storage_cells::AeKey;

/// 1. Registers custom resource channels beyond Item/Fluid/Gas/Energy/Arcane
///    (e.g. Mekanism Pigments/Slurries, Ars Source, Botania Spark mana conduits).
pub trait CustomAeKeyChannel: Send + Sync {
    fn channel_id(&self) -> Identifier;
    fn display_name(&self) -> &str;
    fn supports_key(&self, key: &AeKey) -> bool;
    fn bytes_per_unit(&self, key: &AeKey) -> u64;
}

/// 2. Registers custom Portable / Bulk / MEGA storage cell handlers.
pub trait CustomCellHandler: Send + Sync {
    fn handler_id(&self) -> Identifier;
    fn handles_item(&self, item_id: &Identifier) -> bool;
    fn total_bytes(&self, cell_stack: &ItemStack) -> u64;
    fn idle_drain_mae(&self, cell_stack: &ItemStack) -> u128;
}

/// 3. Registers third-party multipart CableBus attachments (e.g. custom P2P tunnels / buses).
pub trait CustomPartBehavior: Send + Sync {
    fn part_id(&self) -> Identifier;
    fn requires_channel(&self) -> bool;
    fn idle_power_mae(&self) -> u128;
    fn on_neighbor_update(&self, pos: BlockPos, facing: Facing);
}

/// 4. Registers custom Pattern Provider machine dispatchers (e.g. ExtendedAE / Botania / GT).
pub trait ExtendedMachineDriver: Send + Sync {
    fn driver_id(&self) -> Identifier;
    fn matches_block(&self, block_id: &Identifier) -> bool;
    fn accepts_pattern(&self, pattern: &EncodedPattern) -> bool;
    fn push_inputs(&self, pattern: &EncodedPattern, inputs: &[(AeKey, u128)]) -> Result<(), String>;
}

/// 5. Registers custom Wireless Universal / Crafting / Curio terminal variants.
pub trait WirelessTerminalExtension: Send + Sync {
    fn terminal_id(&self) -> Identifier;
    fn menu_id(&self) -> Identifier;
    fn energy_capacity_mae(&self, stack: &ItemStack) -> u128;
    fn validate_extra_access(&self, player: PlayerId, dim: &DimensionId) -> Result<(), String>;
}

/// 6. Hooks into DAG autocrafting branch selection and CPU parallel batch dispatch.
pub trait CraftingSolverHook: Send + Sync {
    fn hook_id(&self) -> Identifier;
    fn adjust_step_priority(&self, pattern: &EncodedPattern, base_score: i64) -> i64;
    fn allow_parallel_dispatch(&self, pattern: &EncodedPattern, cpu_coprocessors: u32) -> bool;
}

/// Central deterministic registry holding all 6 AE2 Addon SPI extension points.
#[derive(Clone, Default)]
pub struct Ae2AddonRegistry {
    key_channels: BTreeMap<Identifier, Arc<dyn CustomAeKeyChannel>>,
    cell_handlers: BTreeMap<Identifier, Arc<dyn CustomCellHandler>>,
    part_behaviors: BTreeMap<Identifier, Arc<dyn CustomPartBehavior>>,
    machine_drivers: BTreeMap<Identifier, Arc<dyn ExtendedMachineDriver>>,
    wireless_terminals: BTreeMap<Identifier, Arc<dyn WirelessTerminalExtension>>,
    crafting_hooks: BTreeMap<Identifier, Arc<dyn CraftingSolverHook>>,
}

impl fmt::Debug for Ae2AddonRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ae2AddonRegistry")
            .field("key_channels", &self.key_channels.len())
            .field("cell_handlers", &self.cell_handlers.len())
            .field("part_behaviors", &self.part_behaviors.len())
            .field("machine_drivers", &self.machine_drivers.len())
            .field("wireless_terminals", &self.wireless_terminals.len())
            .field("crafting_hooks", &self.crafting_hooks.len())
            .finish()
    }
}

impl Ae2AddonRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_key_channel(&mut self, channel: Arc<dyn CustomAeKeyChannel>) {
        self.key_channels.insert(channel.channel_id(), channel);
    }

    pub fn register_cell_handler(&mut self, handler: Arc<dyn CustomCellHandler>) {
        self.cell_handlers.insert(handler.handler_id(), handler);
    }

    pub fn register_part_behavior(&mut self, part: Arc<dyn CustomPartBehavior>) {
        self.part_behaviors.insert(part.part_id(), part);
    }

    pub fn register_machine_driver(&mut self, driver: Arc<dyn ExtendedMachineDriver>) {
        self.machine_drivers.insert(driver.driver_id(), driver);
    }

    pub fn register_wireless_terminal(&mut self, term: Arc<dyn WirelessTerminalExtension>) {
        self.wireless_terminals.insert(term.terminal_id(), term);
    }

    pub fn register_crafting_hook(&mut self, hook: Arc<dyn CraftingSolverHook>) {
        self.crafting_hooks.insert(hook.hook_id(), hook);
    }

    pub fn find_key_channel(&self, key: &AeKey) -> Option<&Arc<dyn CustomAeKeyChannel>> {
        self.key_channels.values().find(|ch| ch.supports_key(key))
    }

    pub fn find_cell_handler(&self, item_id: &Identifier) -> Option<&Arc<dyn CustomCellHandler>> {
        self.cell_handlers
            .values()
            .find(|h| h.handles_item(item_id))
    }

    pub fn part_behavior(&self, part_id: &Identifier) -> Option<&Arc<dyn CustomPartBehavior>> {
        self.part_behaviors.get(part_id)
    }

    pub fn find_machine_driver(
        &self,
        block_id: &Identifier,
    ) -> Option<&Arc<dyn ExtendedMachineDriver>> {
        self.machine_drivers
            .values()
            .find(|d| d.matches_block(block_id))
    }

    pub fn wireless_terminal(
        &self,
        terminal_id: &Identifier,
    ) -> Option<&Arc<dyn WirelessTerminalExtension>> {
        self.wireless_terminals.get(terminal_id)
    }

    pub fn score_pattern_priority(&self, pattern: &EncodedPattern, base_score: i64) -> i64 {
        self.crafting_hooks
            .values()
            .fold(base_score, |acc, hook| hook.adjust_step_priority(pattern, acc))
    }

    pub fn allow_parallel_dispatch(&self, pattern: &EncodedPattern, cpu_coprocessors: u32) -> bool {
        self.crafting_hooks
            .values()
            .all(|hook| hook.allow_parallel_dispatch(pattern, cpu_coprocessors))
    }

    pub fn total_extensions(&self) -> usize {
        self.key_channels.len()
            + self.cell_handlers.len()
            + self.part_behaviors.len()
            + self.machine_drivers.len()
            + self.wireless_terminals.len()
            + self.crafting_hooks.len()
    }
}
