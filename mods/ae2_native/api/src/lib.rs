//! `mod-ae2`: Thin Horizon `9f42064` Trait Mod adapter for Applied Energistics 2.
//!
//! - Depends on `mk_acl = "^0.1"` (injected automatically by `horizon-launcher`).
//! - Uses `mk_acl::domain` as the single shared Rust type identity across `astralsorcery`,
//!   `botania`, `ae2`, and future AE2 addons.
//! - Zero `[[injection]]` entries: skips `horizon-mixins` patching completely.
//! - Strict non-reentrancy: never hold any `RwLock` guard on `universe_lock()` across `host.*` calls.

pub mod acl_interop;
mod cable_raycast;
mod cable_render;
mod ctm_and_blocks;
pub mod domain;
mod grid_runtime;
pub mod guideme_ui;
pub mod i18n;
mod meteorite_gen;
pub mod screen_renderer;
pub mod spatial_ops;
mod villager_fluix;

use horizon_client::mod_api::{
    AddServerReloadListenersEvent, AnalogOutputEvent, BlockChangedEvent,
    BlockEntityContainerEvent, BlockEntityEnergyEvent, BlockEntityEvent, BlockEntityFluidsEvent,
    BlockEntityRenderBoundingBoxEvent, BlockEntitySubmitEvent, BlockEntityTickEvent,
    BlockEntityTicksEvent, BlockEntityUpdateTagEvent, BlockSignalEvent, BlockStateId,
    ChunkLoadEvent, ClientTickPostEvent, CommandEvent, CommandsEvent, Compound, DestroyBlockEvent,
    ExplosionDetonateEvent, Flow, HasAnalogOutputEvent, Hooks, Host, IsSignalSourceEvent,
    ItemBarEvent, ItemEnergyBuffer, ItemEnergyBufferEvent, ItemFluidTankEvent,
    ItemModelPropertyEvent, LevelHost, LevelTickPostEvent, LevelWriteHost, MenuButtonEvent,
    ModContainer, ModEnergyBuffer, ModFluidTanks, NativeScreen, NeighborChangedEvent,
    NetFromClientEvent, NetFromServerEvent, PerformCommandEvent, PlaceBlockEvent,
    PlayerLoggedInEvent, RandomTickEvent, RegisterCommandsEvent, RegisterGoalsEvent, RenderHooks,
    RightClickBlockV2Event, ScreenCharTypedPreEvent, ScreenClickEvent, ScreenDrawEvent,
    ScreenEvent, ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent,
    ScreenMouseButtonReleasedPreEvent, ScreenMouseDraggedPreEvent, ScreenMouseScrolledPreEvent,
    ScreenRenderPostEvent, ScreenTooltipEvent, ServerReloadListenerApplyEvent, ServerStoppingEvent,
    ServerTickEvent, StandaloneModelsEvent, StateForPlacementEvent, TooltipEvent,
    UseItemEvent, UseItemOnEvent, WorldLifecycleEvent, WorldPrimitivesEvent, WorldSubmitEvent,
};

/// Bundled wgpu 30.0.1 WGSL shaders compiled into the AE2 native bundle (`api/data/shaders/`).
pub mod shaders {
    pub const AE2_EMISSIVE_WGSL: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/data/shaders/ae2_emissive.wgsl"
    ));
    pub const AE2_QUANTUM_FIELD_WGSL: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/data/shaders/ae2_quantum_field.wgsl"
    ));
}

pub use acl_interop::addon_registry;
pub use domain::{AE2_MOD_ID, AE2_VERSION};

/// Required Trait Mod entry point called by `horizon-launcher` after `mk_acl::hooks()`.
pub fn hooks() -> Box<dyn Hooks> {
    acl_interop::bootstrap_acl();
    let _ = domain::world_state::universe_lock();
    let _ = (
        shaders::AE2_EMISSIVE_WGSL.len(),
        shaders::AE2_QUANTUM_FIELD_WGSL.len(),
    );
    Box::new(Ae2Hooks)
}

struct Ae2Hooks;

impl Hooks for Ae2Hooks {
    fn render(&self) -> Option<&dyn RenderHooks> {
        Some(&ctm_and_blocks::AE2_RENDER_HOOKS)
    }

    fn world_lifecycle(&self, host: &mut dyn Host, event: &mut WorldLifecycleEvent<'_>) {
        grid_runtime::on_world_lifecycle(host, event);
    }

    fn server_stopping(&self, host: &mut dyn Host, _event: &mut ServerStoppingEvent) {
        grid_runtime::on_server_stopping(host);
    }

    fn server_tick(&self, host: &mut dyn Host, event: &mut ServerTickEvent<'_>) {
        grid_runtime::on_server_tick(host, event);
    }

    fn level_tick_post(&self, host: &mut dyn Host, event: &mut LevelTickPostEvent<'_>) {
        grid_runtime::on_level_tick_post(host, event);
    }

    fn block_changed(&self, level: &dyn LevelHost, event: &mut BlockChangedEvent) {
        grid_runtime::on_block_changed(level, event);
    }

    fn neighbor_changed(&self, level: &dyn LevelHost, event: &mut NeighborChangedEvent) {
        grid_runtime::on_neighbor_changed(level, event);
    }

    fn chunk_load(&self, host: &mut dyn Host, event: &mut ChunkLoadEvent<'_>) {
        meteorite_gen::on_chunk_load(host, event);
    }

    fn explosion_detonate(&self, host: &mut dyn Host, event: &mut ExplosionDetonateEvent<'_>) {
        grid_runtime::on_explosion_detonate(host, event);
    }

    fn add_server_reload_listeners(
        &self,
        host: &mut dyn Host,
        event: &mut AddServerReloadListenersEvent<'_>,
    ) {
        grid_runtime::on_add_reload_listeners(host, event);
    }

    fn server_reload_listener_apply(
        &self,
        host: &mut dyn Host,
        event: &mut ServerReloadListenerApplyEvent<'_>,
    ) {
        grid_runtime::on_reload_listener_apply(host, event);
    }

    fn register_commands(&self, _host: &mut dyn Host, event: &mut RegisterCommandsEvent<'_>) {
        grid_runtime::on_register_commands(event);
    }

    fn command(&self, host: &mut dyn Host, event: &mut CommandEvent<'_>) -> Flow {
        grid_runtime::on_command(host, event)
    }

    fn commands(&self, host: &mut dyn Host, event: &mut CommandsEvent<'_>) {
        grid_runtime::on_commands(host, event);
    }

    fn perform_command(&self, host: &mut dyn Host, event: &mut PerformCommandEvent<'_>) -> Flow {
        grid_runtime::on_perform_command(host, event)
    }

    fn right_click_block_v2(&self, host: &mut dyn Host, event: &mut RightClickBlockV2Event) -> Flow {
        cable_raycast::on_right_click_block_v2(host, event)
    }

    fn use_item_on(&self, host: &mut dyn Host, event: &mut UseItemOnEvent<'_>) -> Flow {
        cable_raycast::on_use_item_on(host, event)
    }

    fn use_item(&self, host: &mut dyn Host, event: &mut UseItemEvent<'_>) -> Flow {
        cable_raycast::on_use_item(host, event)
    }

    fn destroy_block(&self, host: &mut dyn Host, event: &mut DestroyBlockEvent) -> Flow {
        cable_raycast::on_destroy_block(host, event)
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockStateId>> {
        cable_raycast::on_state_for_placement(level, event)
    }

    fn is_signal_source(&self, level: &dyn LevelHost, event: &mut IsSignalSourceEvent) {
        cable_raycast::on_is_signal_source(level, event);
    }

    fn block_signal(&self, level: &dyn LevelHost, event: &mut BlockSignalEvent) {
        cable_raycast::on_block_signal(level, event);
    }

    fn has_analog_output(&self, level: &dyn LevelHost, event: &mut HasAnalogOutputEvent) {
        cable_raycast::on_has_analog_output(level, event);
    }

    fn analog_output(&self, level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        cable_raycast::on_analog_output(level, event);
    }

    fn player_logged_in(&self, host: &mut dyn Host, event: &mut PlayerLoggedInEvent<'_>) {
        grid_runtime::on_player_logged_in(host, event);
    }

    fn random_tick(&self, level: &mut dyn LevelWriteHost, event: &mut RandomTickEvent) -> Flow {
        grid_runtime::on_random_tick(level, event)
    }

    fn place_block(&self, host: &mut dyn Host, event: &mut PlaceBlockEvent<'_>) {
        grid_runtime::on_place_block(host, event);
    }

    fn block_entity_container(
        &self,
        _host: &dyn Host,
        event: &mut BlockEntityContainerEvent<'_>,
    ) -> Option<ModContainer> {
        ctm_and_blocks::on_block_entity_container(event)
    }

    fn block_entity_fluids(
        &self,
        _host: &dyn Host,
        event: &mut BlockEntityFluidsEvent<'_>,
    ) -> Option<ModFluidTanks> {
        ctm_and_blocks::on_block_entity_fluids(event)
    }

    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        ctm_and_blocks::on_block_entity_ticks(event);
    }

    fn block_entity_tick(&self, host: &mut dyn Host, event: &mut BlockEntityTickEvent<'_>) {
        ctm_and_blocks::on_block_entity_tick(host, event);
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        ctm_and_blocks::on_block_entity_update_tag(event)
    }

    fn menu_button(&self, host: &mut dyn Host, event: &mut MenuButtonEvent<'_>) {
        ctm_and_blocks::on_menu_button(host, event);
    }

    fn block_entity(
        &self,
        _host: &mut dyn Host,
        event: &mut BlockEntityEvent<'_>,
    ) -> Option<(String, Compound)> {
        ctm_and_blocks::on_block_entity(event)
    }

    fn block_entity_energy(
        &self,
        _host: &dyn Host,
        event: &mut BlockEntityEnergyEvent<'_>,
    ) -> Option<ModEnergyBuffer> {
        ctm_and_blocks::on_block_entity_energy(event)
    }

    fn standalone_models(&self, event: &mut StandaloneModelsEvent<'_>) {
        cable_render::on_standalone_models(event);
    }

    fn block_entity_render_bounding_box(
        &self,
        _host: &dyn Host,
        event: &mut BlockEntityRenderBoundingBoxEvent<'_>,
    ) {
        cable_render::on_block_entity_render_bounding_box(event);
    }

    fn block_entity_submit(&self, host: &dyn Host, event: &mut BlockEntitySubmitEvent<'_>) {
        ctm_and_blocks::on_block_entity_submit(host, event);
    }

    fn world_submit(&self, host: &dyn Host, event: &mut WorldSubmitEvent<'_>) {
        cable_render::on_world_submit(host, event);
    }

    fn world_primitives(&self, host: &dyn Host, event: &mut WorldPrimitivesEvent<'_>) {
        cable_render::on_world_primitives(host, event);
    }

    fn item_model_property(&self, host: &dyn Host, event: &mut ItemModelPropertyEvent<'_>) {
        ctm_and_blocks::on_item_model_property(host, event);
    }

    fn item_bar(&self, host: &dyn Host, event: &mut ItemBarEvent<'_>) {
        ctm_and_blocks::on_item_bar(host, event);
    }

    fn item_energy_buffer(
        &self,
        _host: &dyn Host,
        event: &mut ItemEnergyBufferEvent<'_>,
    ) -> Option<ItemEnergyBuffer> {
        ctm_and_blocks::on_item_energy_buffer(event)
    }

    fn item_fluid_tank(
        &self,
        _host: &dyn Host,
        event: &mut ItemFluidTankEvent<'_>,
    ) -> Option<i32> {
        ctm_and_blocks::on_item_fluid_tank(event)
    }

    fn net_from_client(&self, host: &mut dyn Host, event: &mut NetFromClientEvent<'_>) {
        grid_runtime::on_net_from_client(host, event);
    }

    fn net_from_server(&self, host: &mut dyn Host, event: &mut NetFromServerEvent<'_>) {
        grid_runtime::on_net_from_server(host, event);
    }

    fn register_goals(&self, event: &mut RegisterGoalsEvent<'_>) {
        villager_fluix::on_register_goals(event);
    }

    fn client_tick_post(&self, host: &mut dyn Host, _event: &mut ClientTickPostEvent) {
        screen_renderer::poll_client_screen_requests(host);
    }

    fn screen(&self, host: &dyn Host, event: &mut ScreenEvent<'_>) -> Option<NativeScreen> {
        screen_renderer::on_screen(host, event)
    }

    fn screen_draw(&self, host: &dyn Host, event: &mut ScreenDrawEvent<'_>) {
        screen_renderer::on_screen_draw(host, event);
    }

    fn screen_click(&self, host: &dyn Host, event: &mut ScreenClickEvent<'_>) -> Option<i32> {
        screen_renderer::on_screen_click(host, event)
    }

    fn screen_tooltip(&self, host: &dyn Host, event: &mut ScreenTooltipEvent<'_>) {
        screen_renderer::on_screen_tooltip(host, event);
    }

    fn screen_render_post(&self, host: &dyn Host, event: &mut ScreenRenderPostEvent<'_>) {
        screen_renderer::on_screen_render_post(host, event);
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn Host,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        screen_renderer::on_screen_mouse_button_pressed_pre(host, event)
    }

    fn screen_mouse_button_released_pre(
        &self,
        host: &dyn Host,
        event: &mut ScreenMouseButtonReleasedPreEvent<'_>,
    ) -> Flow {
        guideme_ui::on_screen_mouse_button_released_pre(host, event)
    }

    fn screen_mouse_dragged_pre(
        &self,
        host: &dyn Host,
        event: &mut ScreenMouseDraggedPreEvent<'_>,
    ) -> Flow {
        guideme_ui::on_screen_mouse_dragged_pre(host, event)
    }

    fn screen_mouse_scrolled_pre(
        &self,
        host: &dyn Host,
        event: &mut ScreenMouseScrolledPreEvent<'_>,
    ) -> Flow {
        screen_renderer::on_screen_mouse_scrolled_pre(host, event)
    }

    fn screen_key_pressed_pre(
        &self,
        host: &dyn Host,
        event: &mut ScreenKeyPressedPreEvent<'_>,
    ) -> Flow {
        screen_renderer::on_screen_key_pressed_pre(host, event)
    }

    fn screen_char_typed_pre(
        &self,
        host: &dyn Host,
        event: &mut ScreenCharTypedPreEvent<'_>,
    ) -> Flow {
        screen_renderer::on_screen_char_typed_pre(host, event)
    }

    fn tooltip(&self, host: &dyn Host, event: &mut TooltipEvent<'_>) {
        screen_renderer::on_tooltip(host, event);
    }
}
