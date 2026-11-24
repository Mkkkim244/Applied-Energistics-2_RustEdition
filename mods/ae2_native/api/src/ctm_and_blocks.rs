//! AE2 BlockEntity declarations, FE energy port buffers, animated Drive LEDs / Chest /
//! Inscriber / Charger / Controller / Molecular Assembler / Crafting Monitor submitters,
//! item energy/fluid/bar/property hooks, and wgpu 30.0.1 depth-tested WGSL `RenderHooks`
//! (`ctm_and_blocks.rs`).

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use horizon_client::mod_api::{
    BlockEntityContainerEvent, BlockEntityEnergyEvent, BlockEntityEvent, BlockEntityFluidsEvent,
    BlockEntitySubmitEvent, BlockEntityTickEvent, BlockEntityTicksEvent, BlockEntityUpdateTagEvent,
    BlockStateId, Compound, CubeFace, Direction, DisplayContext, Host, ItemBarEvent,
    ItemEnergyBuffer, ItemEnergyBufferEvent, ItemFluidTankEvent, ItemModelPropertyEvent,
    ItemStack as HorizonItemStack, MenuButtonEvent, ModContainer, ModEnergyBuffer, ModFluidTanks,
    RenderHooks, RenderNeedsEvent, Tag, Text, WorldDrawnEvent, wgpu,
};

use crate::acl_interop::{
    domain_stack_to_horizon_stack, horizon_stack_to_domain_stack, nbt_tag_to_json_value,
};
use crate::cable_render::rotate_from_north;
use crate::domain::acl::engine::{BlockPos, Identifier, ItemStack as DomainStack, PlayerId};
use crate::domain::buses_planes::MeInterfaceState;
use crate::domain::classic_superset::{BiometricCard, SecurityPermission, SecurityStationState};
use crate::domain::contracts::{Actionable, Facing, PowerConfig};
use crate::domain::crafting_cpu::{CraftingCpuManager, PatternProviderState};
use crate::domain::energy_grid::{
    EnergyCellState, EnergyCellTier, MAE_PER_AE, fe_to_mae, mae_to_fe,
};
use crate::domain::grid_graph::{GridFlags, GridId, GridNodeId, GridNodeKind};
use crate::domain::machines_world::{default_chargeable_item_max_mae, meteorite_compass_angle};
use crate::domain::native_bridge::{
    ae_key_id_str, drive_slot_led_colors, format_compact_u128,
};
use crate::domain::p2p_qnb::QuantumBridgeEndpoint;
use crate::domain::pattern_encoder::EncodedPattern;
use crate::domain::spatial_io::{SpatialAnchorState, SpatialPlotId};
use crate::domain::storage_cells::{
    AeKey, AeKeyType, BasicStorageCellState, CellChannelKind, CellLedState, CellSlot, CellTier,
    CondenserMode, CreativeCellState, IoPortDirection, IoPortOperationMode, UpgradeCard,
};
use crate::domain::world_state::{Ae2DimensionState, universe_lock};
use crate::grid_runtime::{arr_to_pos, current_dimension};
use crate::shaders::{AE2_EMISSIVE_WGSL, AE2_QUANTUM_FIELD_WGSL};

const WHITE_FACES: [Option<CubeFace<'static>>; 6] =
    [Some(CubeFace {
        sprite: "horizon/white",
        uv: None,
    }); 6];

const UNIFORM_STRIDE: u64 = 256;
const MAX_BILLBOARDS_PER_PASS: usize = 8;

pub struct Ae2RenderHooks;
pub static AE2_RENDER_HOOKS: Ae2RenderHooks = Ae2RenderHooks;

struct Ae2ShaderPass {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
}

impl Ae2ShaderPass {
    fn new(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        label: &str,
        wgsl: &str,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(wgsl.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[Some(bgl)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: UNIFORM_STRIDE * (MAX_BILLBOARDS_PER_PASS as u64),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipeline, buffer }
    }

    fn bind_group_with_depth(
        &self,
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        depth_view: &wgpu::TextureView,
        label: &str,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(32),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
            ],
        })
    }
}

struct Ae2GpuPipelines {
    format: wgpu::TextureFormat,
    bgl: wgpu::BindGroupLayout,
    emissive: Ae2ShaderPass,
    quantum_field: Ae2ShaderPass,
}

impl Ae2GpuPipelines {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ae2_shader_uniform_depth_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(32),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        Self {
            format,
            emissive: Ae2ShaderPass::new(device, &bgl, format, "ae2_emissive", AE2_EMISSIVE_WGSL),
            quantum_field: Ae2ShaderPass::new(
                device,
                &bgl,
                format,
                "ae2_quantum_field",
                AE2_QUANTUM_FIELD_WGSL,
            ),
            bgl,
        }
    }
}

fn gpu_pipelines() -> &'static Mutex<Option<Ae2GpuPipelines>> {
    static PIPELINES: OnceLock<Mutex<Option<Ae2GpuPipelines>>> = OnceLock::new();
    PIPELINES.get_or_init(|| Mutex::new(None))
}

fn shader_start_instant() -> &'static Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now)
}

fn uniforms_bytes32(vals: [f32; 8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (idx, v) in vals.into_iter().enumerate() {
        out[idx * 4..idx * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

fn project_world_billboard_rect(
    view_proj_cols: &[f32; 16],
    rel_pos: [f32; 3],
    radius: f32,
    size: [u32; 2],
) -> Option<([f32; 4], f32)> {
    let [dx, dy, dz] = rel_pos;
    let cx = view_proj_cols[0] * dx
        + view_proj_cols[4] * dy
        + view_proj_cols[8] * dz
        + view_proj_cols[12];
    let cy = view_proj_cols[1] * dx
        + view_proj_cols[5] * dy
        + view_proj_cols[9] * dz
        + view_proj_cols[13];
    let cz = view_proj_cols[2] * dx
        + view_proj_cols[6] * dy
        + view_proj_cols[10] * dz
        + view_proj_cols[14];
    let cw = view_proj_cols[3] * dx
        + view_proj_cols[7] * dy
        + view_proj_cols[11] * dz
        + view_proj_cols[15];
    if cw <= 0.1 || size[0] == 0 || size[1] == 0 {
        return None;
    }
    let ndc_x = cx / cw;
    let ndc_y = cy / cw;
    if ndc_x.abs() > 1.35 || ndc_y.abs() > 1.35 {
        return None;
    }
    let px_radius = ((radius / cw) * (size[1] as f32) * 0.65).clamp(16.0, (size[1] as f32) * 0.45);
    let raw_x = (ndc_x * 0.5 + 0.5) * (size[0] as f32) - px_radius * 0.5;
    let raw_y = (0.5 - ndc_y * 0.5) * (size[1] as f32) - px_radius * 0.5;
    let max_x = size[0] as f32;
    let max_y = size[1] as f32;
    let x0 = raw_x.clamp(0.0, (max_x - 1.0).max(0.0));
    let y0 = raw_y.clamp(0.0, (max_y - 1.0).max(0.0));
    let x1 = (raw_x + px_radius).clamp(x0, max_x);
    let y1 = (raw_y + px_radius).clamp(y0, max_y);
    let clamped_w = x1 - x0;
    let clamped_h = y1 - y0;
    if clamped_w < 1.0 || clamped_h < 1.0 {
        return None;
    }
    // Slight reversed-Z forward bias so the block's own surface doesn't self-occlude its rim halo.
    let clip_z = (cz / cw + 0.0025).clamp(0.0, 1.0);
    Some(([x0, y0, clamped_w, clamped_h], clip_z))
}

impl RenderHooks for Ae2RenderHooks {
    fn render_needs(&self, event: &mut RenderNeedsEvent<'_>) {
        event.needs.world_depth = true;
    }

    fn world_drawn(&self, event: &mut WorldDrawnEvent<'_, '_>) {
        let time_sec = shader_start_instant().elapsed().as_secs_f32();
        let cam = event.world.camera;
        let view_proj = event.world.view_proj.to_cols_array();
        let size = event.world.size;
        if size[0] == 0 || size[1] == 0 {
            return;
        }

        let mut controller_rects: Vec<([f32; 4], f32)> = Vec::new();
        let mut quantum_rects: Vec<([f32; 4], f32, f32)> = Vec::new();

        if let Ok(guard) = universe_lock().try_read() {
            for ds in guard.dimensions.values() {
                for &pos in &ds.controllers {
                    if controller_rects.len() >= MAX_BILLBOARDS_PER_PASS {
                        break;
                    }
                    let rel = [
                        (f64::from(pos.x) + 0.5 - cam.x) as f32,
                        (f64::from(pos.y) + 0.5 - cam.y) as f32,
                        (f64::from(pos.z) + 0.5 - cam.z) as f32,
                    ];
                    if let Some((rect, cz)) =
                        project_world_billboard_rect(&view_proj, rel, 0.75, size)
                    {
                        controller_rects.push((rect, cz));
                    }
                }
                for &pos in &ds.quantum_links {
                    if quantum_rects.len() >= MAX_BILLBOARDS_PER_PASS {
                        break;
                    }
                    let rel = [
                        (f64::from(pos.x) + 0.5 - cam.x) as f32,
                        (f64::from(pos.y) + 0.5 - cam.y) as f32,
                        (f64::from(pos.z) + 0.5 - cam.z) as f32,
                    ];
                    if let Some((rect, cz)) =
                        project_world_billboard_rect(&view_proj, rel, 0.85, size)
                    {
                        quantum_rects.push((rect, cz, 0.0));
                    }
                }
                for &pos in &ds.spatial_pylons {
                    if quantum_rects.len() >= MAX_BILLBOARDS_PER_PASS {
                        break;
                    }
                    let rel = [
                        (f64::from(pos.x) + 0.5 - cam.x) as f32,
                        (f64::from(pos.y) + 0.5 - cam.y) as f32,
                        (f64::from(pos.z) + 0.5 - cam.z) as f32,
                    ];
                    if let Some((rect, cz)) =
                        project_world_billboard_rect(&view_proj, rel, 0.85, size)
                    {
                        quantum_rects.push((rect, cz, 1.0));
                    }
                }
            }
        }

        if controller_rects.is_empty() && quantum_rects.is_empty() {
            return;
        }

        let Ok(mut cache) = gpu_pipelines().lock() else {
            return;
        };
        let needs_rebuild = cache
            .as_ref()
            .is_none_or(|p| p.format != event.world.color_format);
        if needs_rebuild {
            *cache = Some(Ae2GpuPipelines::new(
                event.world.device,
                event.world.color_format,
            ));
        }
        let Some(pipelines) = cache.as_ref() else {
            return;
        };

        let fw = size[0] as f32;
        let fh = size[1] as f32;
        let phase = (time_sec * 0.6).sin() * 0.5 + 0.5;

        let emissive_bg = (!controller_rects.is_empty()).then(|| {
            for (i, &(_, cz)) in controller_rects.iter().enumerate() {
                event.world.queue.write_buffer(
                    &pipelines.emissive.buffer,
                    (i as u64) * UNIFORM_STRIDE,
                    &uniforms_bytes32([
                        time_sec,
                        0.28 + 0.5 * phase,
                        0.45,
                        0.96,
                        cz,
                        fw,
                        fh,
                        0.0,
                    ]),
                );
            }
            pipelines.emissive.bind_group_with_depth(
                event.world.device,
                &pipelines.bgl,
                event.world.depth,
                "ae2_emissive_bg",
            )
        });

        let quantum_bg = (!quantum_rects.is_empty()).then(|| {
            for (i, &(_, cz, mode)) in quantum_rects.iter().enumerate() {
                event.world.queue.write_buffer(
                    &pipelines.quantum_field.buffer,
                    (i as u64) * UNIFORM_STRIDE,
                    &uniforms_bytes32([time_sec, 1.0, 0.65, mode, cz, fw, fh, 0.0]),
                );
            }
            pipelines.quantum_field.bind_group_with_depth(
                event.world.device,
                &pipelines.bgl,
                event.world.depth,
                "ae2_quantum_bg",
            )
        });

        let mut pass = event
            .world
            .encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ae2_world_shaders"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: event.world.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

        if let Some(bg) = &emissive_bg {
            pass.set_pipeline(&pipelines.emissive.pipeline);
            for (i, &([rx, ry, rw, rh], _)) in controller_rects.iter().enumerate() {
                let offset = ((i as u64) * UNIFORM_STRIDE) as u32;
                let sx = (rx.floor() as u32).min(size[0].saturating_sub(1));
                let sy = (ry.floor() as u32).min(size[1].saturating_sub(1));
                let sw = (rw.ceil() as u32).clamp(1, size[0].saturating_sub(sx).max(1));
                let sh = (rh.ceil() as u32).clamp(1, size[1].saturating_sub(sy).max(1));
                pass.set_bind_group(0, bg, &[offset]);
                pass.set_viewport(rx, ry, rw, rh, 0.0, 1.0);
                pass.set_scissor_rect(sx, sy, sw, sh);
                pass.draw(0..3, 0..1);
            }
        }

        if let Some(bg) = &quantum_bg {
            pass.set_pipeline(&pipelines.quantum_field.pipeline);
            for (i, &([rx, ry, rw, rh], _, _)) in quantum_rects.iter().enumerate() {
                let offset = ((i as u64) * UNIFORM_STRIDE) as u32;
                let sx = (rx.floor() as u32).min(size[0].saturating_sub(1));
                let sy = (ry.floor() as u32).min(size[1].saturating_sub(1));
                let sw = (rw.ceil() as u32).clamp(1, size[0].saturating_sub(sx).max(1));
                let sh = (rh.ceil() as u32).clamp(1, size[1].saturating_sub(sy).max(1));
                pass.set_bind_group(0, bg, &[offset]);
                pass.set_viewport(rx, ry, rw, rh, 0.0, 1.0);
                pass.set_scissor_rect(sx, sy, sw, sh);
                pass.draw(0..3, 0..1);
            }
        }
    }
}

pub fn on_block_entity(event: &mut BlockEntityEvent<'_>) -> Option<(String, Compound)> {
    let path = event.block.strip_prefix("ae2:")?;
    let is_ae2_be = matches!(
        path,
        "cable_bus"
            | "controller"
            | "drive"
            | "chest"
            | "me_chest"
            | "inscriber"
            | "charger"
            | "interface"
            | "pattern_provider"
            | "molecular_assembler"
            | "spatial_io_port"
            | "spatial_anchor"
            | "quantum_link"
            | "wireless_access_point"
            | "grindstone"
            | "security_station"
            | "crafting_unit"
            | "crafting_accelerator"
            | "crafting_monitor"
            | "condenser"
            | "io_port"
            | "cell_workbench"
            | "energy_acceptor"
            | "energy_cell"
            | "dense_energy_cell"
            | "creative_energy_cell"
            | "vibration_chamber"
            | "crystal_resonance_generator"
            | "growth_accelerator"
            | "sky_stone_tank"
    ) || path.ends_with("_crafting_storage");

    if is_ae2_be {
        Some((event.block.to_owned(), Compound::default()))
    } else {
        None
    }
}

pub fn on_block_entity_container(event: &mut BlockEntityContainerEvent<'_>) -> Option<ModContainer> {
    let all_range = |n: usize| -> Vec<usize> { (0..n).collect() };
    let container = match event.block {
        "ae2:drive" => ModContainer {
            slots: 10,
            faces: std::array::from_fn(|_| all_range(10)),
            inputs: all_range(10),
            outputs: all_range(10),
            menu: Some("ae2:drive".to_owned()),
        },
        "ae2:me_chest" | "ae2:chest" => ModContainer {
            slots: 2,
            faces: std::array::from_fn(|_| vec![0, 1]),
            inputs: vec![0, 1],
            outputs: vec![0, 1],
            menu: Some("ae2:me_chest".to_owned()),
        },
        "ae2:inscriber" => ModContainer {
            slots: 8,
            faces: [
                vec![2, 3],
                vec![0],
                vec![1, 3],
                vec![1, 3],
                vec![1, 3],
                vec![1, 3],
            ],
            inputs: vec![0, 1, 2],
            outputs: vec![3],
            menu: Some("ae2:inscriber".to_owned()),
        },
        "ae2:charger" => ModContainer {
            slots: 1,
            faces: std::array::from_fn(|_| vec![0]),
            inputs: vec![0],
            outputs: vec![0],
            menu: Some("ae2:charger".to_owned()),
        },
        "ae2:interface" => ModContainer {
            slots: 22,
            faces: std::array::from_fn(|_| (9..18).collect()),
            inputs: (9..18).collect(),
            outputs: (9..18).collect(),
            menu: Some("ae2:interface".to_owned()),
        },
        "ae2:pattern_provider" => ModContainer {
            slots: 10,
            faces: std::array::from_fn(|_| all_range(9)),
            inputs: all_range(9),
            outputs: all_range(9),
            menu: Some("ae2:pattern_provider".to_owned()),
        },
        "ae2:molecular_assembler" => ModContainer {
            slots: 15,
            faces: std::array::from_fn(|_| all_range(11)),
            inputs: all_range(10),
            outputs: vec![10],
            menu: Some("ae2:molecular_assembler".to_owned()),
        },
        "ae2:cell_workbench" => ModContainer {
            slots: 69,
            faces: Default::default(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            menu: Some("ae2:cell_workbench".to_owned()),
        },
        "ae2:io_port" => ModContainer {
            slots: 17,
            faces: [
                (6..12).collect(),
                (0..6).collect(),
                (0..6).collect(),
                (0..6).collect(),
                (0..6).collect(),
                (0..6).collect(),
            ],
            inputs: (0..6).collect(),
            outputs: (6..12).collect(),
            menu: Some("ae2:io_port".to_owned()),
        },
        "ae2:condenser" => ModContainer {
            slots: 3,
            faces: std::array::from_fn(|_| vec![0, 2]),
            inputs: vec![0],
            outputs: vec![2],
            menu: Some("ae2:condenser".to_owned()),
        },
        "ae2:spatial_io_port" => ModContainer {
            slots: 2,
            faces: [vec![1], vec![0], vec![0], vec![0], vec![0], vec![0]],
            inputs: vec![0],
            outputs: vec![1],
            menu: Some("ae2:spatial_io_port".to_owned()),
        },
        "ae2:spatial_anchor" => ModContainer {
            slots: 1,
            faces: Default::default(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            menu: Some("ae2:spatial_anchor".to_owned()),
        },
        "ae2:vibration_chamber" => ModContainer {
            slots: 5,
            faces: std::array::from_fn(|_| vec![0]),
            inputs: vec![0],
            outputs: Vec::new(),
            menu: Some("ae2:vibration_chamber".to_owned()),
        },
        "ae2:sky_stone_chest" | "ae2:smooth_sky_stone_chest" => ModContainer {
            slots: 27,
            faces: std::array::from_fn(|_| all_range(27)),
            inputs: all_range(27),
            outputs: all_range(27),
            menu: Some("ae2:sky_chest".to_owned()),
        },
        "ae2:wireless_access_point" => ModContainer {
            slots: 1,
            faces: std::array::from_fn(|_| vec![0]),
            inputs: vec![0],
            outputs: vec![0],
            menu: Some("ae2:wireless_access_point".to_owned()),
        },
        "ae2:grindstone" => ModContainer {
            slots: 7,
            faces: [
                vec![3, 4, 5],
                vec![0, 1, 2],
                vec![0, 1, 2],
                vec![0, 1, 2],
                vec![0, 1, 2],
                vec![0, 1, 2],
            ],
            inputs: vec![0, 1, 2],
            outputs: vec![3, 4, 5],
            menu: Some("ae2:grindstone".to_owned()),
        },
        "ae2:security_station" => ModContainer {
            slots: 6,
            faces: Default::default(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            menu: Some("ae2:security_station".to_owned()),
        },
        "ae2:quantum_link" => ModContainer {
            slots: 1,
            faces: std::array::from_fn(|_| vec![0]),
            inputs: vec![0],
            outputs: vec![0],
            menu: Some("ae2:qnb".to_owned()),
        },
        "ae2:crafting_unit"
        | "ae2:crafting_accelerator"
        | "ae2:crafting_monitor"
        | "ae2:1k_crafting_storage"
        | "ae2:4k_crafting_storage"
        | "ae2:16k_crafting_storage"
        | "ae2:64k_crafting_storage"
        | "ae2:256k_crafting_storage" => ModContainer {
            slots: 1,
            faces: Default::default(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            menu: Some("ae2:crafting_cpu".to_owned()),
        },
        _ => return None,
    };
    Some(container)
}

pub fn on_block_entity_fluids(event: &mut BlockEntityFluidsEvent<'_>) -> Option<ModFluidTanks> {
    match event.block {
        "ae2:sky_stone_tank" => Some(ModFluidTanks {
            tanks: vec![16_000],
            faces: std::array::from_fn(|_| vec![0]),
            inputs: vec![0],
            outputs: vec![0],
        }),
        "ae2:condenser" => Some(ModFluidTanks {
            tanks: vec![16_000],
            faces: std::array::from_fn(|_| vec![0]),
            inputs: vec![0],
            outputs: Vec::new(),
        }),
        _ => None,
    }
}

pub fn on_block_entity_ticks(event: &mut BlockEntityTicksEvent<'_>) {
    let Some(path) = event.block.strip_prefix("ae2:") else {
        return;
    };
    if matches!(
        path,
        "drive"
            | "me_chest"
            | "chest"
            | "inscriber"
            | "charger"
            | "condenser"
            | "io_port"
            | "vibration_chamber"
            | "energy_acceptor"
            | "energy_cell"
            | "dense_energy_cell"
            | "creative_energy_cell"
            | "crystal_resonance_generator"
            | "growth_accelerator"
            | "wireless_access_point"
            | "spatial_io_port"
            | "spatial_anchor"
            | "molecular_assembler"
            | "controller"
            | "grindstone"
            | "quantum_link"
            | "quantum_ring"
            | "interface"
            | "cell_workbench"
            | "pattern_provider"
            | "security_station"
            | "crafting_unit"
            | "crafting_accelerator"
            | "crafting_monitor"
            | "sky_stone_tank"
    ) || path.ends_with("_crafting_storage")
    {
        event.ticks = true;
    }
}

pub fn read_nbt_i64(nbt: &Compound, key: &str) -> Option<i64> {
    for (k, v) in nbt {
        if k.to_string_lossy() == key {
            return match v {
                Tag::Byte(n) => Some(i64::from(*n)),
                Tag::Short(n) => Some(i64::from(*n)),
                Tag::Int(n) => Some(i64::from(*n)),
                Tag::Long(n) => Some(*n),
                _ => None,
            };
        }
    }
    None
}

pub fn read_nbt_str(nbt: &Compound, key: &str) -> Option<String> {
    for (k, v) in nbt {
        if k.to_string_lossy() == key {
            if let Tag::String(s) = v {
                return Some(s.to_string_lossy());
            }
            return None;
        }
    }
    None
}

fn write_custom_tag(stack: &mut HorizonItemStack, key: &str, value: Tag) {
    let mut map = stack.custom_data().cloned().unwrap_or_default();
    map.insert(key.into(), value);
    stack
        .data_mut()
        .set_other("minecraft:custom_data", Some(Tag::Compound(map)));
    stack.tidy();
}

pub fn read_item_energy_mae(stack: &HorizonItemStack, default_max_mae: u128) -> u128 {
    let Some(custom) = stack.custom_data() else {
        return 0;
    };
    let power_cfg = PowerConfig::default();
    let he = read_nbt_i64(custom, "horizon_energy").map(|v| v.max(0) as u128);
    let synced_he = read_nbt_i64(custom, "ae2_synced_he").map(|v| v.max(0) as u128);
    let em = read_custom_u128(stack, "energy_mae");
    if let Some(fe_val) = he
        && (Some(fe_val) != synced_he || em.is_none())
    {
        return fe_to_mae(fe_val, &power_cfg).min(default_max_mae);
    }
    em.unwrap_or(0).min(default_max_mae)
}

pub fn write_item_energy_mae(
    stack: &mut HorizonItemStack,
    energy_mae: u128,
    max_energy_mae: u128,
) {
    let clamped = energy_mae.min(max_energy_mae);
    let fe = mae_to_fe(clamped, &PowerConfig::default()).min(i32::MAX as u128) as i32;
    let mut map = stack.custom_data().cloned().unwrap_or_default();
    map.insert(
        "energy_mae".into(),
        Tag::Long(clamped.min(i64::MAX as u128) as i64),
    );
    map.insert(
        "max_energy_mae".into(),
        Tag::Long(max_energy_mae.min(i64::MAX as u128) as i64),
    );
    map.insert("ae2_synced_he".into(), Tag::Int(fe));
    if fe > 0 {
        map.insert("horizon_energy".into(), Tag::Int(fe));
    } else {
        map.remove(&"horizon_energy".into());
    }
    stack
        .data_mut()
        .set_other("minecraft:custom_data", Some(Tag::Compound(map)));
    stack.tidy();
}

fn parse_cell_tier(suffix: &str) -> Option<CellTier> {
    match suffix {
        "1k" => Some(CellTier::Tier1k),
        "4k" => Some(CellTier::Tier4k),
        "16k" => Some(CellTier::Tier16k),
        "64k" => Some(CellTier::Tier64k),
        "256k" => Some(CellTier::Tier256k),
        _ => None,
    }
}

pub fn cell_slot_from_horizon_stack(stack: &HorizonItemStack) -> Option<CellSlot> {
    if let Some(custom) = stack.custom_data()
        && let Some(raw) = read_nbt_str(custom, "ae2_cell_state")
        && let Ok(parsed) = serde_json::from_str::<CellSlot>(&raw)
    {
        return Some(parsed);
    }
    let id = stack.item.as_ref();
    if id == "ae2:creative_storage_cell" {
        return Some(CellSlot::Creative(CreativeCellState::default()));
    }
    if let Some(sfx) = id.strip_prefix("ae2:item_storage_cell_")
        && let Some(tier) = parse_cell_tier(sfx)
    {
        return Some(CellSlot::Basic(BasicStorageCellState::new(
            tier,
            CellChannelKind::Item,
        )));
    }
    if let Some(sfx) = id.strip_prefix("ae2:fluid_storage_cell_")
        && let Some(tier) = parse_cell_tier(sfx)
    {
        return Some(CellSlot::Basic(BasicStorageCellState::new(
            tier,
            CellChannelKind::Fluid,
        )));
    }
    None
}

pub fn write_cell_slot_to_horizon_stack(stack: &mut HorizonItemStack, cell: &CellSlot) {
    let mut map = stack.custom_data().cloned().unwrap_or_default();
    if let Ok(encoded) = serde_json::to_string(cell) {
        map.insert("ae2_cell_state".into(), Tag::String(encoded.as_str().into()));
    }
    match cell {
        CellSlot::Basic(b) => {
            map.insert(
                "used_bytes".into(),
                Tag::Long(b.used_bytes().min(i64::MAX as u64) as i64),
            );
            map.insert("total_bytes".into(), Tag::Long(b.tier.total_bytes() as i64));
            map.insert("used_types".into(), Tag::Int(b.stored_types() as i32));
            map.insert("max_types".into(), Tag::Int(b.max_types() as i32));
        }
        CellSlot::Creative(_) => {
            map.remove(&"used_bytes".into());
            map.remove(&"total_bytes".into());
        }
    }
    stack
        .data_mut()
        .set_other("minecraft:custom_data", Some(Tag::Compound(map)));
    stack.tidy();
}

pub fn portable_cell_from_horizon_stack(
    stack: &HorizonItemStack,
) -> Option<crate::domain::storage_cells::PortableCellState> {
    let id = stack.item.as_ref();
    let (tier, channel) = if let Some(sfx) = id.strip_prefix("ae2:portable_item_cell_") {
        (parse_cell_tier(sfx)?, CellChannelKind::Item)
    } else if let Some(sfx) = id.strip_prefix("ae2:portable_fluid_cell_") {
        (parse_cell_tier(sfx)?, CellChannelKind::Fluid)
    } else {
        return None;
    };
    let mut state = crate::domain::storage_cells::PortableCellState::new(tier, channel);
    if let Some(CellSlot::Basic(basic)) = cell_slot_from_horizon_stack(stack) {
        state.cell = basic;
    }
    state.stored_mae = read_item_energy_mae(stack, state.capacity_mae);
    Some(state)
}

pub fn write_portable_cell_to_horizon_stack(
    stack: &mut HorizonItemStack,
    state: &crate::domain::storage_cells::PortableCellState,
) {
    write_cell_slot_to_horizon_stack(stack, &CellSlot::Basic(state.cell.clone()));
    write_item_energy_mae(stack, state.stored_mae, state.capacity_mae);
}

fn cell_hash_token(cell: &CellSlot, id: &str) -> String {
    let json = serde_json::to_string(cell).unwrap_or_default();
    let mut h: u64 = 0x517cc1b727220a95;
    for b in id.bytes().chain(json.bytes()) {
        h = h.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ u64::from(b);
    }
    format!("{id}:{h:016x}")
}

fn sync_cell_slot_bidir(
    nbt: &mut Compound,
    items: &mut [Option<HorizonItemStack>],
    item_idx: usize,
    tok_key: &str,
    domain_slot: &mut Option<CellSlot>,
) -> bool {
    let prev_tok = read_nbt_str(nbt, tok_key).unwrap_or_default();
    let Some(slot_ref) = items.get_mut(item_idx) else {
        return false;
    };
    match slot_ref {
        None => {
            let had = domain_slot.take().is_some();
            if !prev_tok.is_empty() {
                nbt.remove(&tok_key.into());
            }
            had
        }
        Some(hstack) => {
            let stack_tok = hstack
                .custom_data()
                .and_then(|c| read_nbt_str(c, "ae2_be_tok"))
                .unwrap_or_default();
            if let Some(live_cell) = domain_slot.as_ref()
                && !prev_tok.is_empty()
                && prev_tok == stack_tok
            {
                let next_tok = cell_hash_token(live_cell, hstack.item.as_ref());
                if next_tok != prev_tok {
                    write_cell_slot_to_horizon_stack(hstack, live_cell);
                    write_custom_tag(hstack, "ae2_be_tok", Tag::String(next_tok.as_str().into()));
                    nbt.insert(tok_key.into(), Tag::String(next_tok.as_str().into()));
                }
                false
            } else if let Some(parsed) = cell_slot_from_horizon_stack(hstack) {
                let next_tok = cell_hash_token(&parsed, hstack.item.as_ref());
                write_cell_slot_to_horizon_stack(hstack, &parsed);
                write_custom_tag(hstack, "ae2_be_tok", Tag::String(next_tok.as_str().into()));
                nbt.insert(tok_key.into(), Tag::String(next_tok.as_str().into()));
                *domain_slot = Some(parsed);
                true
            } else {
                false
            }
        }
    }
}

fn payload_map_hash(map: &std::collections::BTreeMap<String, serde_json::Value>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (k, v) in map {
        for b in k
            .bytes()
            .chain([b'='])
            .chain(v.to_string().bytes())
            .chain([b';'])
        {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

fn stack_signature(slot: &Option<HorizonItemStack>) -> String {
    match slot {
        None => String::new(),
        Some(s) => {
            let mut map = std::collections::BTreeMap::new();
            if let Some(custom) = s.custom_data() {
                for (k, v) in custom {
                    map.insert(k.to_string_lossy(), nbt_tag_to_json_value(v));
                }
            }
            let h = if map.is_empty() { 0 } else { payload_map_hash(&map) };
            format!("{}#{}#{h:016x}", s.item.as_ref(), s.count)
        }
    }
}

fn domain_signature(slot: &Option<DomainStack>) -> String {
    match slot {
        None => String::new(),
        Some(s) => {
            let h = if s.payload.is_empty() {
                0
            } else {
                payload_map_hash(&s.payload)
            };
            format!("{}#{}#{h:016x}", s.item_id.as_str(), s.count)
        }
    }
}

fn sync_domain_slot_bidir(
    nbt: &mut Compound,
    items: &mut [Option<HorizonItemStack>],
    item_idx: usize,
    snap_key: &str,
    domain_slot: &mut Option<DomainStack>,
) -> bool {
    let prev_snap = read_nbt_str(nbt, snap_key).unwrap_or_default();
    let Some(slot_ref) = items.get_mut(item_idx) else {
        return false;
    };
    let cur_item_sig = stack_signature(slot_ref);
    let mut changed = false;
    if cur_item_sig != prev_snap {
        *domain_slot = slot_ref.as_ref().map(horizon_stack_to_domain_stack);
        changed = true;
    } else {
        let cur_dom_sig = domain_signature(domain_slot);
        if cur_dom_sig != prev_snap {
            *slot_ref = domain_slot.as_ref().map(domain_stack_to_horizon_stack);
            changed = true;
        }
    }
    let final_sig = stack_signature(slot_ref);
    if final_sig.is_empty() {
        if !prev_snap.is_empty() {
            nbt.remove(&snap_key.into());
        }
    } else if final_sig != prev_snap {
        nbt.insert(snap_key.into(), Tag::String(final_sig.as_str().into()));
    }
    changed
}

fn solid_fuel_burn_ticks(item_id: &str) -> Option<(u32, Option<&'static str>)> {
    match item_id {
        "minecraft:lava_bucket" => Some((20_000, Some("minecraft:bucket"))),
        "minecraft:coal_block" => Some((16_000, None)),
        "minecraft:dried_kelp_block" => Some((4_000, None)),
        "minecraft:blaze_rod" => Some((2_400, None)),
        "minecraft:coal" | "minecraft:charcoal" => Some((1_600, None)),
        "minecraft:bamboo_block"
        | "minecraft:oak_planks"
        | "minecraft:spruce_planks"
        | "minecraft:birch_planks"
        | "minecraft:jungle_planks"
        | "minecraft:acacia_planks"
        | "minecraft:dark_oak_planks"
        | "minecraft:mangrove_planks"
        | "minecraft:cherry_planks"
        | "minecraft:crimson_planks"
        | "minecraft:warped_planks"
        | "minecraft:oak_log"
        | "minecraft:spruce_log"
        | "minecraft:birch_log" => Some((300, None)),
        "minecraft:stick" => Some((100, None)),
        _ if item_id.ends_with("_planks") || item_id.ends_with("_log") || item_id.ends_with("_wood") => {
            Some((300, None))
        }
        _ => None,
    }
}

fn drain_condenser_fluid_tank(nbt: &mut Compound) -> u64 {
    let Some(Tag::List(list)) = nbt.get_mut(&"fluids".into()) else {
        return 0;
    };
    let Some(Tag::Compound(tank0)) = list.first_mut() else {
        return 0;
    };
    let fluid_nonempty = match tank0.get(&"Fluid".into()) {
        Some(Tag::String(s)) => s.to_string_lossy() != "minecraft:empty",
        _ => false,
    };
    let amount = match tank0.get(&"Amount".into()) {
        Some(Tag::Int(n)) => (*n).max(0) as u64,
        _ => 0,
    };
    if !fluid_nonempty || amount == 0 {
        return 0;
    }
    tank0.insert("Fluid".into(), Tag::String("minecraft:empty".into()));
    tank0.insert("Amount".into(), Tag::Int(0));
    amount
}

fn pos_in_formed_cpu(ds: &Ae2DimensionState, pos: BlockPos) -> bool {
    ds.node_positions
        .get(&pos)
        .and_then(|nid| ds.grid_graph.node(*nid))
        .and_then(|n| ds.crafting_cpus.get(&n.grid_id))
        .is_some_and(|mgr: &CraftingCpuManager| {
            mgr.cpus.iter().any(|cpu| {
                let bmin = cpu.specs.bounds_min;
                let bmax = cpu.specs.bounds_max;
                pos.x >= bmin.x
                    && pos.x <= bmax.x
                    && pos.y >= bmin.y
                    && pos.y <= bmax.y
                    && pos.z >= bmin.z
                    && pos.z <= bmax.z
            })
        })
}

pub fn on_block_entity_tick(host: &mut dyn Host, event: &mut BlockEntityTickEvent<'_>) {
    if !event.entity.id.starts_with("ae2:") {
        return;
    }
    let dim = current_dimension(host);
    let pos = arr_to_pos(event.pos);
    let be_id = event.entity.id.clone();
    let fe_in = read_nbt_i64(&event.entity.nbt, "energy").unwrap_or(0).max(0) as u128;

    let mut prop_updates: Vec<(&'static str, &'static str)> = Vec::new();
    let mut notify_comparators = false;
    let mut dirty = false;
    let mut inscriber_auto_export: Option<(BlockPos, HorizonItemStack)> = None;
    let mut qnb_ep_update: Option<QuantumBridgeEndpoint> = None;

    {
        let Ok(mut guard) = universe_lock().write() else {
            return;
        };
        let power_cfg = guard.server_config.power.clone();
        let channel_mode = guard.server_config.channels.channel_mode;
        let ds = guard.dim_mut(&dim);

        // Ensure block entity exists in domain graph if loaded from chunk without prior PlaceBlockEvent
        if !ds.node_positions.contains_key(&pos)
            && !matches!(be_id.as_str(), "ae2:sky_stone_tank" | "ae2:grindstone" | "ae2:cable_bus")
        {
            let kind = match be_id.as_str() {
                "ae2:controller" => GridNodeKind::Controller,
                "ae2:quantum_link" => GridNodeKind::QuantumBridge { link_id: 0 },
                _ => GridNodeKind::Machine {
                    block_id: Identifier::unchecked(&be_id),
                },
            };
            let flags = match be_id.as_str() {
                "ae2:controller" => GridFlags::DENSE_CAPACITY,
                "ae2:energy_acceptor"
                | "ae2:energy_cell"
                | "ae2:dense_energy_cell"
                | "ae2:creative_energy_cell"
                | "ae2:vibration_chamber"
                | "ae2:crystal_resonance_generator"
                | "ae2:inscriber"
                | "ae2:charger"
                | "ae2:condenser"
                | "ae2:growth_accelerator" => GridFlags::NONE,
                _ => GridFlags::REQUIRE_CHANNEL,
            };
            if be_id == "ae2:controller" {
                ds.controllers.insert(pos);
            }
            let idle = if be_id == "ae2:controller" { 6_000 } else { 0 };
            ds.register_machine_node(&dim, pos, kind, flags, idle, channel_mode);
            dirty = true;
        }

        let nid_opt = ds.node_positions.get(&pos).copied();
        let grid_id_opt = nid_opt
            .and_then(|nid| ds.grid_graph.node(nid))
            .map(|n| n.grid_id);
        let grid_powered = grid_id_opt
            .and_then(|gid| ds.energy_grids.get(&gid))
            .is_some_and(|e| e.powered);

        match be_id.as_str() {
            "ae2:energy_acceptor" => {
                if fe_in > 0
                    && let Some(gid) = grid_id_opt
                {
                    let mae = fe_to_mae(fe_in, &power_cfg);
                    let overflow = ds
                        .energy_grids
                        .entry(gid)
                        .or_default()
                        .inject_power(mae, Actionable::Modulate);
                    let left_fe = mae_to_fe(overflow, &power_cfg).min(i32::MAX as u128) as i32;
                    event.entity.nbt.insert("energy".into(), Tag::Int(left_fe));
                    if left_fe as u128 != fe_in {
                        dirty = true;
                    }
                }
            }
            "ae2:energy_cell" | "ae2:dense_energy_cell" | "ae2:creative_energy_cell" => {
                let tier = match be_id.as_str() {
                    "ae2:dense_energy_cell" => EnergyCellTier::Dense,
                    "ae2:creative_energy_cell" => EnergyCellTier::Creative,
                    _ => EnergyCellTier::Standard,
                };
                let prev_synced = read_nbt_i64(&event.entity.nbt, "ae2_synced_fe")
                    .unwrap_or(0)
                    .max(0) as u128;
                let mut cell_state = ds
                    .energy_cells
                    .get(&pos)
                    .cloned()
                    .unwrap_or_else(|| EnergyCellState::new(tier));
                if tier != EnergyCellTier::Creative {
                    if fe_in > prev_synced {
                        let added = fe_to_mae(fe_in - prev_synced, &power_cfg);
                        cell_state.inject(added, Actionable::Modulate);
                        dirty = true;
                    } else if fe_in < prev_synced {
                        let taken = fe_to_mae(prev_synced - fe_in, &power_cfg);
                        cell_state.extract(taken, Actionable::Modulate);
                        dirty = true;
                    }
                }
                if let Some(&nid) = ds.node_positions.get(&pos)
                    && let Some(node) = ds.grid_graph.node(nid)
                {
                    let grid_cells = &mut ds.energy_grids.entry(node.grid_id).or_default().cells;
                    if dirty {
                        grid_cells.insert(nid, cell_state.clone());
                    } else if let Some(live) = grid_cells.get(&nid) {
                        cell_state = live.clone();
                    }
                }
                ds.energy_cells.insert(pos, cell_state.clone());
                let cur_fe = mae_to_fe(cell_state.stored_mae, &power_cfg)
                    .min(i32::MAX as u128) as i32;
                event.entity.nbt.insert("energy".into(), Tag::Int(cur_fe));
                event
                    .entity
                    .nbt
                    .insert("ae2_synced_fe".into(), Tag::Int(cur_fe));
                if tier != EnergyCellTier::Creative {
                    let stage = match cell_state.fill_level() {
                        0 => "0",
                        1 => "1",
                        2 => "2",
                        3 => "3",
                        _ => "4",
                    };
                    prop_updates.push(("fullness", stage));
                }
            }
            "ae2:inscriber" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let ins = ds.inscribers.entry(pos).or_default();
                let prev_synced = read_nbt_i64(&entity.nbt, "ae2_synced_fe")
                    .unwrap_or(0)
                    .max(0) as u128;
                if fe_in > prev_synced {
                    let add = fe_to_mae(fe_in - prev_synced, &power_cfg);
                    let free = ins.max_buffer_mae.saturating_sub(ins.internal_buffer_mae);
                    ins.internal_buffer_mae += add.min(free);
                    dirty = true;
                }
                dirty |= sync_domain_slot_bidir(&mut entity.nbt, &mut entity.items, 0, "ae2_s0", &mut ins.top);
                dirty |= sync_domain_slot_bidir(&mut entity.nbt, &mut entity.items, 1, "ae2_s1", &mut ins.middle);
                dirty |= sync_domain_slot_bidir(&mut entity.nbt, &mut entity.items, 2, "ae2_s2", &mut ins.bottom);
                dirty |= sync_domain_slot_bidir(&mut entity.nbt, &mut entity.items, 3, "ae2_s3", &mut ins.output);
                let mut next_upgrades = Vec::new();
                if let Some(upgs) = entity.items.get(4..8) {
                    let mut accel_count = 0usize;
                    for st in upgs.iter().flatten() {
                        match st.item.as_ref() {
                            "ae2:speed_card" => {
                                let take = (st.count as usize).min(4usize.saturating_sub(accel_count));
                                for _ in 0..take {
                                    next_upgrades.push(UpgradeCard::Acceleration);
                                }
                                accel_count += take;
                            }
                            "ae2:capacity_card" => {
                                for _ in 0..(st.count as usize).min(4) {
                                    next_upgrades.push(UpgradeCard::Capacity);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                ins.upgrades = next_upgrades;
                let cur_fe = mae_to_fe(ins.internal_buffer_mae, &power_cfg)
                    .min(i32::MAX as u128) as i32;
                entity.nbt.insert("energy".into(), Tag::Int(cur_fe));
                entity.nbt.insert("ae2_synced_fe".into(), Tag::Int(cur_fe));
                let flags = (i32::from(ins.auto_export)) | (i32::from(ins.separate_sides) << 1);
                entity.data = vec![
                    ins.progress as i32,
                    ins.max_progress.max(1) as i32,
                    (ins.internal_buffer_mae / MAE_PER_AE).min(i32::MAX as u128) as i32,
                    flags,
                ];
                if ins.auto_export
                    && let Some(Some(out_stack)) = entity.items.get(3)
                    && out_stack.count > 0
                {
                    inscriber_auto_export = Some((pos, out_stack.clone()));
                }
            }
            "ae2:charger" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let chg = ds.chargers.entry(pos).or_default();
                let prev_synced = read_nbt_i64(&entity.nbt, "ae2_synced_fe")
                    .unwrap_or(0)
                    .max(0) as u128;
                if fe_in > prev_synced {
                    let add = fe_to_mae(fe_in - prev_synced, &power_cfg);
                    let free = chg.max_buffer_mae.saturating_sub(chg.internal_buffer_mae);
                    chg.internal_buffer_mae += add.min(free);
                    dirty = true;
                }
                if chg.stack.is_none()
                    && let Some(out) = chg.output.take()
                {
                    chg.stack = Some(out);
                    dirty = true;
                }
                if let Some(Some(st)) = entity.items.first_mut()
                    && let Some(max_mae) = default_chargeable_item_max_mae(st.item.as_ref())
                {
                    let unified = read_item_energy_mae(st, max_mae);
                    let cur_em = read_custom_u128(st, "energy_mae");
                    let cur_max = read_custom_u128(st, "max_energy_mae");
                    if cur_em != Some(unified) || cur_max != Some(max_mae) {
                        write_item_energy_mae(st, unified, max_mae);
                        dirty = true;
                    }
                }
                dirty |= sync_domain_slot_bidir(
                    &mut entity.nbt,
                    &mut entity.items,
                    0,
                    "ae2_s0",
                    &mut chg.stack,
                );
                if let Some(Some(st)) = entity.items.first_mut()
                    && let Some(max_mae) = default_chargeable_item_max_mae(st.item.as_ref())
                {
                    let em = read_custom_u128(st, "energy_mae").unwrap_or(0);
                    let expected_fe = mae_to_fe(em, &power_cfg).min(i32::MAX as u128) as i32;
                    let cur_he = st
                        .custom_data()
                        .and_then(|c| read_nbt_i64(c, "horizon_energy"))
                        .unwrap_or(0) as i32;
                    if cur_he != expected_fe {
                        write_item_energy_mae(st, em, max_mae);
                        let next_sig = stack_signature(&Some(st.clone()));
                        entity
                            .nbt
                            .insert("ae2_s0".into(), Tag::String(next_sig.as_str().into()));
                    }
                }
                let cur_fe = mae_to_fe(chg.internal_buffer_mae, &power_cfg)
                    .min(i32::MAX as u128) as i32;
                entity.nbt.insert("energy".into(), Tag::Int(cur_fe));
                entity.nbt.insert("ae2_synced_fe".into(), Tag::Int(cur_fe));
                entity.data = vec![
                    (chg.progress_mae / MAE_PER_AE).min(i32::MAX as u128) as i32,
                    1600,
                    (chg.internal_buffer_mae / MAE_PER_AE).min(i32::MAX as u128) as i32,
                    0,
                ];
            }
            "ae2:drive" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let drive = ds.drives.entry(pos).or_default();
                drive.powered = grid_powered;
                let before_pop = drive.populated_slot_count();
                let mut slot_changed = false;
                for idx in 0..10 {
                    let key = format!("ae2_tok_{idx}");
                    slot_changed |= sync_cell_slot_bidir(
                        &mut entity.nbt,
                        &mut entity.items,
                        idx,
                        &key,
                        &mut drive.slots[idx],
                    );
                }
                let after_pop = drive.populated_slot_count();
                if before_pop != after_pop {
                    notify_comparators = true;
                }
                if slot_changed {
                    dirty = true;
                    ds.solve_all_dirty_grids(channel_mode);
                }
            }
            "ae2:me_chest" | "ae2:chest" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let chest = ds.me_chests.entry(pos).or_default();
                chest.powered = grid_powered;
                let was_some = chest.slot.is_some();
                let slot_changed = sync_cell_slot_bidir(
                    &mut entity.nbt,
                    &mut entity.items,
                    0,
                    "ae2_tok_0",
                    &mut chest.slot,
                );
                if was_some != chest.slot.is_some() {
                    notify_comparators = true;
                }
                let lights_on = chest.powered && chest.slot.is_some();
                prop_updates.push(("lights_on", if lights_on { "true" } else { "false" }));
                if slot_changed {
                    dirty = true;
                    ds.solve_all_dirty_grids(channel_mode);
                }
            }
            "ae2:io_port" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let io = ds.io_ports.entry(pos).or_default();
                for idx in 0..6 {
                    let key = format!("ae2_tok_in_{idx}");
                    dirty |= sync_cell_slot_bidir(
                        &mut entity.nbt,
                        &mut entity.items,
                        idx,
                        &key,
                        &mut io.input_slots[idx],
                    );
                }
                for idx in 0..6 {
                    let key = format!("ae2_tok_out_{idx}");
                    dirty |= sync_cell_slot_bidir(
                        &mut entity.nbt,
                        &mut entity.items,
                        6 + idx,
                        &key,
                        &mut io.output_slots[idx],
                    );
                }
                io.acceleration_cards = entity
                    .items
                    .get(12..17)
                    .map_or(0, |upgs| {
                        upgs.iter()
                            .flatten()
                            .filter(|s| s.item.as_ref() == "ae2:speed_card")
                            .map(|s| s.count.min(5) as u8)
                            .sum::<u8>()
                    })
                    .min(5);
                prop_updates.push(("powered", if grid_powered { "true" } else { "false" }));
                let dir_i = match io.direction {
                    IoPortDirection::CellToNetwork => 0,
                    IoPortDirection::NetworkToCell => 1,
                };
                let op_i = match io.operation_mode {
                    IoPortOperationMode::Empty => 0,
                    IoPortOperationMode::Work => 1,
                    IoPortOperationMode::Full => 2,
                };
                entity.data = vec![dir_i, op_i, i32::from(io.acceleration_cards), 0];
            }
            "ae2:condenser" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let cond = ds.condensers.entry(pos).or_default();
                cond.installed_component = entity.items.get(1).and_then(|s| s.as_ref()).and_then(|st| {
                    match st.item.as_ref() {
                        "ae2:cell_component_1k" => Some(CellTier::Tier1k),
                        "ae2:cell_component_4k" => Some(CellTier::Tier4k),
                        "ae2:cell_component_16k" => Some(CellTier::Tier16k),
                        "ae2:cell_component_64k" => Some(CellTier::Tier64k),
                        "ae2:cell_component_256k" => Some(CellTier::Tier256k),
                        _ => None,
                    }
                });
                if let Some(in_slot) = entity.items.get_mut(0)
                    && let Some(st) = in_slot.as_ref()
                {
                    let accepted = cond.insert_matter(u64::from(st.count.max(1)));
                    if accepted > 0 {
                        *in_slot = None;
                        dirty = true;
                    }
                }
                let mb = drain_condenser_fluid_tank(&mut entity.nbt);
                if mb > 0 && cond.insert_fluid_mb(mb) > 0 {
                    dirty = true;
                }
                if let Some(out_slot) = entity.items.get_mut(2) {
                    if cond.singularities_out > 0 {
                        match out_slot {
                            None => {
                                let take = cond.singularities_out.min(64);
                                cond.singularities_out -= take;
                                *out_slot = Some(HorizonItemStack::new(
                                    "ae2:singularity",
                                    take as u32,
                                ));
                                dirty = true;
                            }
                            Some(ex) if ex.item.as_ref() == "ae2:singularity" && ex.count < 64 => {
                                let free = u64::from(64 - ex.count);
                                let take = cond.singularities_out.min(free);
                                cond.singularities_out -= take;
                                ex.count += take as u32;
                                dirty = true;
                            }
                            _ => {}
                        }
                    } else if cond.matter_balls_out > 0 {
                        match out_slot {
                            None => {
                                let take = cond.matter_balls_out.min(64);
                                cond.matter_balls_out -= take;
                                *out_slot = Some(HorizonItemStack::new(
                                    "ae2:matter_ball",
                                    take as u32,
                                ));
                                dirty = true;
                            }
                            Some(ex) if ex.item.as_ref() == "ae2:matter_ball" && ex.count < 64 => {
                                let free = u64::from(64 - ex.count);
                                let take = cond.matter_balls_out.min(free);
                                cond.matter_balls_out -= take;
                                ex.count += take as u32;
                                dirty = true;
                            }
                            _ => {}
                        }
                    }
                }
                let (thresh, mode_i) = match cond.mode {
                    CondenserMode::Trash => (1, 0),
                    CondenserMode::MatterBalls => (256, 1),
                    CondenserMode::Singularity => (256_000, 2),
                };
                entity.data = vec![
                    cond.stored_progress.min(i32::MAX as u64) as i32,
                    thresh,
                    mode_i,
                    0,
                ];
            }
            "ae2:vibration_chamber" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let mut vc = ds.vibration_chambers.get(&pos).cloned().unwrap_or_default();
                let mut fed_now = false;
                if vc.fuel_burn_remaining == 0
                    && let Some(fuel_slot) = entity.items.first_mut()
                    && let Some(st) = fuel_slot.as_mut()
                    && let Some((burn_ticks, remainder)) = solid_fuel_burn_ticks(st.item.as_ref())
                    && vc.insert_fuel(burn_ticks)
                {
                    fed_now = true;
                    dirty = true;
                    if let Some(rem_id) = remainder {
                        *fuel_slot = Some(HorizonItemStack::new(rem_id, 1));
                    } else if st.count <= 1 {
                        *fuel_slot = None;
                    } else {
                        st.count -= 1;
                    }
                }
                let (e_cards, s_cards) = entity.items.get(1..5).map_or((0u8, 0u8), |upgs| {
                    let mut e = 0u32;
                    let mut s = 0u32;
                    for st in upgs.iter().flatten() {
                        if st.item.as_ref() == "ae2:energy_card" {
                            e += st.count;
                        } else if st.item.as_ref() == "ae2:speed_card" {
                            s += st.count;
                        }
                    }
                    (e.min(3) as u8, s.min(3) as u8)
                });
                if let Some(&nid) = ds.node_positions.get(&pos)
                    && let Some(node) = ds.grid_graph.node(nid)
                {
                    let map = &mut ds
                        .energy_grids
                        .entry(node.grid_id)
                        .or_default()
                        .vibration_chambers;
                    if fed_now {
                        vc.energy_cards = e_cards;
                        vc.acceleration_cards = s_cards;
                        map.insert(nid, vc.clone());
                    } else if let Some(live) = map.get_mut(&nid) {
                        live.energy_cards = e_cards;
                        live.acceleration_cards = s_cards;
                        vc = live.clone();
                    }
                } else {
                    vc.energy_cards = e_cards;
                    vc.acceleration_cards = s_cards;
                }
                ds.vibration_chambers.insert(pos, vc.clone());
                prop_updates.push((
                    "active",
                    if vc.fuel_burn_remaining > 0 { "true" } else { "false" },
                ));
                entity.data = vec![
                    vc.fuel_burn_remaining as i32,
                    vc.fuel_burn_total.max(1) as i32,
                    (vc.current_generation_mae_per_tick() / MAE_PER_AE).min(i32::MAX as u128) as i32,
                    vc.speed as i32,
                ];
            }
            "ae2:growth_accelerator" => {
                if fe_in > 0
                    && let Some(gid) = grid_id_opt
                {
                    let mae = fe_to_mae(fe_in, &power_cfg);
                    let overflow = ds
                        .energy_grids
                        .entry(gid)
                        .or_default()
                        .inject_power(mae, Actionable::Modulate);
                    let left_fe = mae_to_fe(overflow, &power_cfg).min(i32::MAX as u128) as i32;
                    event.entity.nbt.insert("energy".into(), Tag::Int(left_fe));
                }
                let powered = ds.growth_accelerators.get(&pos).is_some_and(|g| g.powered);
                prop_updates.push(("powered", if powered { "true" } else { "false" }));
            }
            "ae2:wireless_access_point" => {
                let boosters = event
                    .entity
                    .items
                    .first()
                    .and_then(|s| s.as_ref())
                    .filter(|s| s.item.as_ref() == "ae2:wireless_booster")
                    .map_or(0, |s| s.count.min(64) as u8);
                if let Some(wap) = ds.wireless_aps.get_mut(&pos) {
                    if wap.booster_cards != boosters {
                        wap.booster_cards = boosters;
                        dirty = true;
                    }
                }
                let has_channel = ds
                    .node_positions
                    .get(&pos)
                    .and_then(|nid| ds.grid_graph.node(*nid))
                    .is_some_and(|n| n.active && n.assigned_channel);
                let state = if has_channel && grid_powered {
                    "has_channel"
                } else if grid_powered {
                    "on"
                } else {
                    "off"
                };
                prop_updates.push(("state", state));
            }
            "ae2:spatial_io_port" => {
                let mut allocated_plot: Option<SpatialPlotId> = None;
                if let Some(Some(cell_stack)) = event.entity.items.first_mut() {
                    let existing_plot = read_custom_u128(cell_stack, "spatial_plot_id")
                        .and_then(|n| u32::try_from(n).ok())
                        .map(SpatialPlotId);
                    if let Some(pid) = existing_plot {
                        allocated_plot = Some(pid);
                    } else if let Some(tier) = match cell_stack.item.as_ref() {
                        "ae2:spatial_storage_cell_2" => {
                            Some(crate::domain::spatial_io::SpatialCellTier::Cell2Cubed)
                        }
                        "ae2:spatial_storage_cell_16" => {
                            Some(crate::domain::spatial_io::SpatialCellTier::Cell16Cubed)
                        }
                        "ae2:spatial_storage_cell_128" => {
                            Some(crate::domain::spatial_io::SpatialCellTier::Cell128Cubed)
                        }
                        _ => None,
                    } {
                        let size = guard
                            .dim(&dim)
                            .and_then(|d| crate::spatial_ops::detect_spatial_region_around(d, pos))
                            .map(|r| r.dimensions())
                            .unwrap_or((tier.max_side(), tier.max_side(), tier.max_side()));
                        if let Ok(alloc) = guard.spatial_manager.allocate_plot(tier, size) {
                            write_custom_tag(
                                cell_stack,
                                "spatial_plot_id",
                                Tag::Int(alloc.plot_id.0 as i32),
                            );
                            allocated_plot = Some(alloc.plot_id);
                            dirty = true;
                        }
                    }
                }
                let ds = guard.dim_mut(&dim);
                ds.spatial_io_ports.insert(pos, allocated_plot);
                prop_updates.push(("powered", if grid_powered { "true" } else { "false" }));
            }
            "ae2:spatial_anchor" => {
                let active = ds.spatial_anchors.get(&pos).is_some_and(|a| a.active);
                prop_updates.push(("powered", if active { "true" } else { "false" }));
            }
            "ae2:molecular_assembler" => {
                let prog = ds
                    .molecular_assemblers
                    .get(&pos)
                    .map_or(0, |ma| i32::from(ma.progress_bps));
                prop_updates.push(("powered", if grid_powered { "true" } else { "false" }));
                event.entity.data = vec![prog, 10_000, 0, 0];
            }
            "ae2:controller" => {
                let state = if let Some(gid) = grid_id_opt {
                    if matches!(
                        crate::domain::channels::validate_controllers(&ds.grid_graph, gid),
                        crate::domain::channels::ControllerState::Conflict(_)
                    ) {
                        "conflicted"
                    } else if grid_powered {
                        "online"
                    } else {
                        "offline"
                    }
                } else {
                    "offline"
                };
                prop_updates.push(("state", state));
            }
            "ae2:grindstone" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let gs = ds.grindstones.entry(pos).or_default();
                for idx in 0..3 {
                    let k = format!("ae2_gs_in_{idx}");
                    dirty |= sync_domain_slot_bidir(
                        &mut entity.nbt,
                        &mut entity.items,
                        idx,
                        &k,
                        &mut gs.input_slots[idx],
                    );
                    let ok = format!("ae2_gs_out_{idx}");
                    dirty |= sync_domain_slot_bidir(
                        &mut entity.nbt,
                        &mut entity.items,
                        3 + idx,
                        &ok,
                        &mut gs.output_slots[idx],
                    );
                }
                entity.data = vec![i32::from(gs.turns), 8];
            }
            "ae2:interface" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let owner_grid = grid_id_opt.unwrap_or(GridId(1));
                let iface = ds
                    .interfaces
                    .entry(pos)
                    .or_insert_with(|| MeInterfaceState::new(owner_grid, 0));
                if let Some(gid) = grid_id_opt
                    && iface.owner_grid != gid
                {
                    iface.owner_grid = gid;
                    dirty = true;
                }
                for i in 0..9 {
                    let next_cfg = entity
                        .items
                        .get(i)
                        .and_then(|s| s.as_ref())
                        .filter(|st| st.count > 0)
                        .map(|st| (AeKey::item(st.item.as_ref()), u128::from(st.count)));
                    if iface.config_slots[i] != next_cfg {
                        iface.config_slots[i] = next_cfg;
                        dirty = true;
                    }
                }
                for i in 0..9 {
                    let existing_non_item = iface.storage_slots[i]
                        .as_ref()
                        .is_some_and(|(k, _)| k.key_type() != AeKeyType::Item);
                    if existing_non_item {
                        continue;
                    }
                    let mut dom_slot: Option<DomainStack> =
                        iface.storage_slots[i].as_ref().map(|(k, amt)| {
                            DomainStack::new(
                                Identifier::unchecked(ae_key_id_str(k)),
                                (*amt).min(u128::from(u32::MAX)) as u32,
                            )
                        });
                    let snap_k = format!("ae2_if_s{i}");
                    if sync_domain_slot_bidir(
                        &mut entity.nbt,
                        &mut entity.items,
                        9 + i,
                        &snap_k,
                        &mut dom_slot,
                    ) {
                        iface.storage_slots[i] = dom_slot.map(|st| {
                            (
                                AeKey::item(st.item_id.as_str()),
                                u128::from(st.count.max(1)),
                            )
                        });
                        dirty = true;
                    }
                }
            }
            "ae2:cell_workbench" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let mut filter: Vec<AeKey> = Vec::new();
                if let Some(cfg_slice) = entity.items.get(1..64) {
                    for st in cfg_slice.iter().flatten() {
                        let k = AeKey::item(st.item.as_ref());
                        if !filter.contains(&k) {
                            filter.push(k);
                        }
                    }
                }
                let mut upgrades: Vec<UpgradeCard> = Vec::new();
                if let Some(upg_slice) = entity.items.get(64..69) {
                    for st in upg_slice.iter().flatten() {
                        let card = match st.item.as_ref() {
                            "ae2:fuzzy_card" => Some(UpgradeCard::Fuzzy),
                            "ae2:inverter_card" => Some(UpgradeCard::Inverter),
                            "ae2:void_card" => Some(UpgradeCard::OverflowDestruction),
                            "ae2:equal_distribution_card" => {
                                Some(UpgradeCard::EqualDistribution)
                            }
                            _ => None,
                        };
                        if let Some(c) = card {
                            upgrades.push(c);
                        }
                    }
                }
                if let Some(Some(cell_stack)) = entity.items.first_mut()
                    && let Some(CellSlot::Basic(mut basic)) =
                        cell_slot_from_horizon_stack(cell_stack)
                    && (basic.partition != filter || basic.upgrades != upgrades)
                {
                    basic.partition = filter;
                    basic.upgrades = upgrades;
                    write_cell_slot_to_horizon_stack(cell_stack, &CellSlot::Basic(basic));
                    dirty = true;
                }
            }
            "ae2:pattern_provider" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let prov_nid = nid_opt.unwrap_or(GridNodeId(0));
                let prov = ds
                    .pattern_providers
                    .entry(pos)
                    .or_insert_with(|| PatternProviderState::new(prov_nid));
                prov.node_id = prov_nid;
                let mut next_pids = Vec::new();
                let mut decoded_patterns = Vec::new();
                if let Some(pat_slots) = entity.items.get(0..9) {
                    for st in pat_slots.iter().flatten() {
                        if matches!(
                            st.item.as_ref(),
                            "ae2:crafting_pattern"
                                | "ae2:processing_pattern"
                                | "ae2:smithing_table_pattern"
                                | "ae2:stonecutting_pattern"
                        ) && let Some(cdata) = st.custom_data()
                            && let Some(raw_pat) = read_nbt_str(cdata, "ae2_encoded_pattern")
                            && let Ok(pat) = serde_json::from_str::<EncodedPattern>(&raw_pat)
                        {
                            next_pids.push(pat.id);
                            decoded_patterns.push(pat);
                        }
                    }
                }
                if prov.patterns != next_pids {
                    prov.patterns = next_pids;
                    dirty = true;
                }
                if prov.target_nodes.is_empty() {
                    let mut auto_targets = Vec::new();
                    for face in Facing::ALL {
                        let nb = face.offset_pos(pos);
                        if ds.interfaces.contains_key(&nb)
                            && let Some(&inid) = ds.node_positions.get(&nb)
                        {
                            auto_targets.push(inid);
                        }
                    }
                    if !auto_targets.is_empty() {
                        prov.target_nodes = auto_targets;
                        dirty = true;
                    }
                }
                for pat in decoded_patterns {
                    if ds.encoded_patterns.get(&pat.id) != Some(&pat) {
                        ds.encoded_patterns.insert(pat.id, pat);
                        dirty = true;
                    }
                }
            }
            "ae2:security_station" => {
                let entity = std::ops::DerefMut::deref_mut(event.entity);
                let sec = ds
                    .security_stations
                    .entry(pos)
                    .or_insert_with(|| SecurityStationState::new(PlayerId(0)));
                let mut next_cards = Vec::new();
                let mut next_blank = std::collections::BTreeSet::new();
                if let Some(slot_slice) = entity.items.get(0..6) {
                    for st in slot_slice.iter().flatten() {
                        if st.item.as_ref() != "ae2:biometric_card" {
                            continue;
                        }
                        let cdata = st.custom_data();
                        let bound_player = cdata
                            .and_then(|c| read_nbt_str(c, "bound_player_uuid"))
                            .and_then(|s| s.parse::<u128>().ok())
                            .map(PlayerId::from_u128);
                        let perms_raw = cdata
                            .and_then(|c| read_nbt_str(c, "permissions"))
                            .unwrap_or_else(|| "inject,extract,craft,build".to_owned());
                        let mut permissions = std::collections::BTreeSet::new();
                        for tok in perms_raw.split(',') {
                            match tok.trim() {
                                "inject" => {
                                    permissions.insert(SecurityPermission::Inject);
                                }
                                "extract" => {
                                    permissions.insert(SecurityPermission::Extract);
                                }
                                "craft" => {
                                    permissions.insert(SecurityPermission::Craft);
                                }
                                "build" => {
                                    permissions.insert(SecurityPermission::Build);
                                }
                                "security" => {
                                    permissions.insert(SecurityPermission::Security);
                                }
                                _ => {}
                            }
                        }
                        if let Some(pid) = bound_player {
                            next_cards.retain(|c: &BiometricCard| c.bound_player != Some(pid));
                            next_cards.push(BiometricCard {
                                bound_player: Some(pid),
                                permissions,
                            });
                        } else {
                            next_blank = permissions;
                        }
                    }
                }
                if sec.cards != next_cards || sec.default_blank_permissions != next_blank {
                    sec.cards = next_cards;
                    sec.default_blank_permissions = next_blank;
                    dirty = true;
                }
                prop_updates.push(("powered", if grid_powered { "true" } else { "false" }));
            }
            "ae2:quantum_link" | "ae2:quantum_ring" => {
                let formed = ds.quantum_links.iter().any(|&lpos| {
                    let dx = (lpos.x - pos.x).abs();
                    let dy = (lpos.y - pos.y).abs();
                    let dz = (lpos.z - pos.z).abs();
                    dx <= 1
                        && dy <= 1
                        && dz <= 1
                        && crate::domain::contracts::Facing::ALL
                            .iter()
                            .filter(|f| ds.quantum_rings.contains(&f.offset_pos(lpos)))
                            .count()
                            >= 4
                });
                prop_updates.push(("formed", if formed { "true" } else { "false" }));
                if be_id == "ae2:quantum_link"
                    && let Some(nid) = nid_opt
                {
                    let freq = event
                        .entity
                        .items
                        .first()
                        .and_then(|s| s.as_ref())
                        .filter(|st| st.item.as_ref() == "ae2:quantum_entangled_singularity")
                        .and_then(|st| read_custom_u128(st, "freq"))
                        .and_then(|v| u64::try_from(v).ok())
                        .filter(|&v| v > 0);
                    qnb_ep_update = Some(QuantumBridgeEndpoint {
                        node_id: nid,
                        dim: dim.clone(),
                        center_pos: pos,
                        ring_formed: formed,
                        singularity_id: freq,
                        has_local_power: formed && grid_powered,
                    });
                }
            }
            other if other == "ae2:crafting_unit"
                || other == "ae2:crafting_accelerator"
                || other == "ae2:crafting_monitor"
                || other.ends_with("_crafting_storage") =>
            {
                let formed = pos_in_formed_cpu(ds, pos);
                prop_updates.push(("formed", if formed { "true" } else { "false" }));
            }
            _ => {}
        }

        if let Some(ep) = qnb_ep_update {
            guard.upsert_qnb_endpoint(ep);
        }
        if dirty {
            guard.dirty = true;
        }
    }

    if let Some((exp_pos, mut rem_stack)) = inscriber_auto_export {
        let dirs = [
            (Direction::Up, [0, -1, 0]),
            (Direction::South, [0, 0, -1]),
            (Direction::North, [0, 0, 1]),
            (Direction::West, [1, 0, 0]),
            (Direction::East, [-1, 0, 0]),
            (Direction::Down, [0, 1, 0]),
        ];
        let mut exported_any = false;
        let mut cleared = false;
        for (insert_face, d) in dirs {
            let adj = [exp_pos.x + d[0], exp_pos.y + d[1], exp_pos.z + d[2]];
            match host.insert_item(adj, insert_face, rem_stack.clone()) {
                None => {
                    cleared = true;
                    exported_any = true;
                    break;
                }
                Some(left) if left.count == 0 => {
                    cleared = true;
                    exported_any = true;
                    break;
                }
                Some(left) if left.count < rem_stack.count => {
                    rem_stack = left;
                    exported_any = true;
                }
                _ => {}
            }
        }
        if exported_any {
            let next_slot = if cleared { None } else { Some(rem_stack) };
            let next_sig = stack_signature(&next_slot);
            if let Some(slot3) = event.entity.items.get_mut(3) {
                *slot3 = next_slot.clone();
            }
            if next_sig.is_empty() {
                event.entity.nbt.remove(&"ae2_s3".into());
            } else {
                event
                    .entity
                    .nbt
                    .insert("ae2_s3".into(), Tag::String(next_sig.as_str().into()));
            }
            if let Ok(mut guard) = universe_lock().write() {
                let ds = guard.dim_mut(&dim);
                if let Some(ins) = ds.inscribers.get_mut(&exp_pos) {
                    ins.output = next_slot.as_ref().map(horizon_stack_to_domain_stack);
                }
                guard.dirty = true;
            }
        }
    }

    if !prop_updates.is_empty() {
        for (k, v) in prop_updates {
            if host.block_property(event.pos, k).as_deref() != Some(v) {
                let _ = host.set_block_property(event.pos, k, v);
            }
        }
    }
    if notify_comparators {
        let _ = host.update_output_neighbors(dim.0.as_str(), event.pos);
    }
}

pub fn on_block_entity_update_tag(event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
    if !event.entity.id.starts_with("ae2:") {
        return None;
    }
    let mut tag = event.entity.nbt.clone();
    let updates = event.entity.take_client_update_fields();
    for (k, v) in updates {
        tag.insert(k, v);
    }
    Some(tag)
}

pub fn on_menu_button(host: &mut dyn Host, event: &mut MenuButtonEvent<'_>) {
    if !event.entity.id.starts_with("ae2:") {
        return;
    }
    let dim = current_dimension(host);
    let pos = arr_to_pos(event.pos);
    let mut pending_spatial: Option<(
        SpatialPlotId,
        crate::domain::spatial_io::SpatialPylonRegion,
    )> = None;

    {
        let Ok(mut guard) = universe_lock().write() else {
            return;
        };
        let ds = guard.dim_mut(&dim);
        match event.id {
            1 => {
                let ins = ds.inscribers.entry(pos).or_default();
                ins.auto_export = !ins.auto_export;
                guard.dirty = true;
            }
            2 => {
                let ins = ds.inscribers.entry(pos).or_default();
                ins.separate_sides = !ins.separate_sides;
                guard.dirty = true;
            }
            3 => {
                let cond = ds.condensers.entry(pos).or_default();
                cond.mode = match cond.mode {
                    CondenserMode::Trash => CondenserMode::MatterBalls,
                    CondenserMode::MatterBalls => CondenserMode::Singularity,
                    CondenserMode::Singularity => CondenserMode::Trash,
                };
                guard.dirty = true;
            }
            4 => {
                let io = ds.io_ports.entry(pos).or_default();
                io.direction = match io.direction {
                    IoPortDirection::CellToNetwork => IoPortDirection::NetworkToCell,
                    IoPortDirection::NetworkToCell => IoPortDirection::CellToNetwork,
                };
                guard.dirty = true;
            }
            5 => {
                let io = ds.io_ports.entry(pos).or_default();
                io.operation_mode = match io.operation_mode {
                    IoPortOperationMode::Empty => IoPortOperationMode::Work,
                    IoPortOperationMode::Work => IoPortOperationMode::Full,
                    IoPortOperationMode::Full => IoPortOperationMode::Empty,
                };
                guard.dirty = true;
            }
            6 => {
                let anc = ds
                    .spatial_anchors
                    .entry(pos)
                    .or_insert_with(|| SpatialAnchorState::new("ae2"));
                anc.overlay_visible = !anc.overlay_visible;
                guard.dirty = true;
            }
            7 if event.entity.id == "ae2:spatial_io_port" => {
                if let Some(Some(plot_id)) = ds.spatial_io_ports.get(&pos).copied()
                    && let Some(region) = crate::spatial_ops::detect_spatial_region_around(ds, pos)
                {
                    pending_spatial = Some((plot_id, region));
                }
            }
            _ => {}
        }
    }

    if let Some((plot_id, region)) = pending_spatial {
        let acting = host.acting_player();
        let (actor, actor_name, notify_uuid) = match &acting {
            Some(p) => (PlayerId::from_u128(p.uuid), p.name.clone(), Some(p.uuid)),
            None => (PlayerId(0), "ae2".to_owned(), None),
        };
        match crate::spatial_ops::execute_host_spatial_swap_at(
            host,
            plot_id,
            region,
            &dim,
            Some(pos),
            actor,
            &actor_name,
        ) {
            Ok(outcome) => {
                if event.entity.items.len() >= 2
                    && event.entity.items[1].is_none()
                    && let Some(cell) = event.entity.items[0].take()
                {
                    event.entity.items[1] = Some(cell);
                }
                if let Some(uuid) = notify_uuid {
                    let plot_s = plot_id.0.to_string();
                    let cnt_s = outcome.swapped_block_count.to_string();
                    let _ = host.tell(
                        uuid,
                        crate::i18n::text_fmt("ae2.chat.spatial_swapped", &[&plot_s, &cnt_s]),
                    );
                }
            }
            Err(err) => {
                if let Some(uuid) = notify_uuid {
                    let err_s = format!("{err:?}");
                    let _ = host.tell(
                        uuid,
                        crate::i18n::text_fmt("ae2.chat.spatial_blocked", &[&err_s]),
                    );
                }
            }
        }
    } else if event.id == 7 && event.entity.id == "ae2:spatial_io_port" {
        if let Some(p) = host.acting_player() {
            let _ = host.tell(p.uuid, crate::i18n::text("ae2.chat.spatial_need_cell"));
        }
    }

    host.block_entity_sync(event.pos);
}

pub fn on_block_entity_energy(event: &mut BlockEntityEnergyEvent<'_>) -> Option<ModEnergyBuffer> {
    let buffer = match event.block {
        "ae2:energy_acceptor" | "ae2:cable_energy_acceptor" => ModEnergyBuffer {
            capacity: 64_000,
            max_insert: 64_000,
            max_extract: 0,
            insert_faces: [true; 6],
            extract_faces: [false; 6],
        },
        "ae2:energy_cell" => ModEnergyBuffer {
            capacity: 400_000,
            max_insert: 3_200,
            max_extract: 3_200,
            insert_faces: [true; 6],
            extract_faces: [true; 6],
        },
        "ae2:dense_energy_cell" => ModEnergyBuffer {
            capacity: 3_200_000,
            max_insert: 25_600,
            max_extract: 25_600,
            insert_faces: [true; 6],
            extract_faces: [true; 6],
        },
        "ae2:charger" | "ae2:inscriber" | "ae2:growth_accelerator" => ModEnergyBuffer {
            capacity: 3_200,
            max_insert: 1_600,
            max_extract: 0,
            insert_faces: [true; 6],
            extract_faces: [false; 6],
        },
        _ => return None,
    };
    Some(buffer)
}

pub fn read_custom_u128(stack: &HorizonItemStack, key: &str) -> Option<u128> {
    let custom = stack.custom_data()?;
    for (k, v) in custom {
        if k.to_string_lossy() == key {
            return match v {
                Tag::Byte(n) => u128::try_from(*n).ok(),
                Tag::Short(n) => u128::try_from(*n).ok(),
                Tag::Int(n) => u128::try_from(*n).ok(),
                Tag::Long(n) => u128::try_from(*n).ok(),
                Tag::String(s) => s.to_string_lossy().parse::<u128>().ok(),
                _ => match nbt_tag_to_json_value(v) {
                    serde_json::Value::Number(num) => num.as_u64().map(u128::from),
                    serde_json::Value::String(s) => s.parse::<u128>().ok(),
                    _ => None,
                },
            };
        }
    }
    None
}

fn default_item_capacity_mae(id: &str) -> Option<u128> {
    default_chargeable_item_max_mae(id)
}

pub fn on_item_bar(_host: &dyn Host, event: &mut ItemBarEvent<'_>) {
    let id = event.stack.item.as_ref();
    if let Some(default_max) = default_item_capacity_mae(id)
        && event.stack.custom_data().is_some_and(|c| {
            read_custom_u128(event.stack, "energy_mae").is_some()
                || read_nbt_i64(c, "horizon_energy").is_some()
                || read_custom_u128(event.stack, "max_energy_mae").is_some()
        })
    {
        let cur = read_item_energy_mae(event.stack, default_max);
        let max = read_custom_u128(event.stack, "max_energy_mae")
            .unwrap_or(default_max)
            .max(1);
        let fill = ((cur as f64) / (max as f64)).clamp(0.0, 1.0);
        let width = (fill * 13.0).round().clamp(0.0, 13.0) as i32;
        *event.bar = Some((width, 0x38_C8_FF));
        return;
    }

    if (id.starts_with("ae2:item_storage_cell_")
        || id.starts_with("ae2:fluid_storage_cell_")
        || id.starts_with("ae2:spatial_storage_cell_"))
        && let (Some(used), Some(total)) = (
            read_custom_u128(event.stack, "used_bytes"),
            read_custom_u128(event.stack, "total_bytes"),
        )
        && total > 0
    {
        let fill = ((used as f64) / (total as f64)).clamp(0.0, 1.0);
        let width = (fill * 13.0).round().clamp(0.0, 13.0) as i32;
        let rgb = if fill >= 0.99 {
            0xFF_36_4A
        } else if fill >= 0.75 {
            0xFF_B3_2E
        } else {
            0x4C_C8_FF
        };
        *event.bar = Some((width, rgb));
    }
}

pub fn on_item_energy_buffer(event: &mut ItemEnergyBufferEvent<'_>) -> Option<ItemEnergyBuffer> {
    match event.item {
        "ae2:energy_cell" => Some(ItemEnergyBuffer {
            capacity: 400_000,
            max_insert: 3_200,
            max_extract: 3_200,
        }),
        "ae2:dense_energy_cell" => Some(ItemEnergyBuffer {
            capacity: 3_200_000,
            max_insert: 25_600,
            max_extract: 25_600,
        }),
        "ae2:wireless_terminal" | "ae2:wireless_crafting_terminal" => Some(ItemEnergyBuffer {
            capacity: 3_200_000,
            max_insert: 16_000,
            max_extract: 0,
        }),
        "ae2:entropy_manipulator" | "ae2:matter_cannon" | "ae2:color_applicator" => {
            Some(ItemEnergyBuffer {
                capacity: 400_000,
                max_insert: 3_200,
                max_extract: 0,
            })
        }
        "ae2:charged_staff" => Some(ItemEnergyBuffer {
            capacity: 16_000,
            max_insert: 640,
            max_extract: 0,
        }),
        s if s.starts_with("ae2:portable_item_cell_") || s.starts_with("ae2:portable_fluid_cell_") => {
            Some(ItemEnergyBuffer {
                capacity: 40_000,
                max_insert: 800,
                max_extract: 0,
            })
        }
        _ => None,
    }
}

pub fn on_item_fluid_tank(event: &mut ItemFluidTankEvent<'_>) -> Option<i32> {
    if event.item == "ae2:sky_stone_tank" {
        Some(16_000)
    } else {
        None
    }
}

pub fn on_item_model_property(host: &dyn Host, event: &mut ItemModelPropertyEvent<'_>) {
    if event.stack.item == "ae2:meteorite_compass" {
        let dim = current_dimension(host);
        if let Some(player) = host.acting_player()
            && let Ok(guard) = universe_lock().try_read()
        {
            let ppos = BlockPos::new(
                player.position[0].floor() as i32,
                player.position[1].floor() as i32,
                player.position[2].floor() as i32,
            );
            let nearest = guard.dim(&dim).and_then(|d| d.nearest_meteorite(ppos));
            let _angle = meteorite_compass_angle(ppos, 0.0, nearest, guard.tick_counter);
            event.value = nearest.is_some();
        }
        return;
    }

    if matches!(event.property, "ae2:powered" | "ae2:charged")
        && let Some(Some(serde_json::Value::Object(custom))) =
            event.stack.patch.get("minecraft:custom_data")
    {
        let parse_val = |k: &str| {
            custom.get(k).and_then(|v| {
                v.as_u64()
                    .map(u128::from)
                    .or_else(|| v.as_str()?.parse().ok())
            })
        };
        let energy = parse_val("energy_mae").unwrap_or(0);
        let horizon_e = parse_val("horizon_energy").unwrap_or(0);
        if energy > 0 || horizon_e > 0 {
            event.value = true;
        }
    }
}

fn facing_from_state(host: &dyn Host, state: BlockStateId) -> Facing {
    match host.block_state_property(state, "facing") {
        Some("south") => Facing::South,
        Some("west") => Facing::West,
        Some("east") => Facing::East,
        Some("up") => Facing::Up,
        Some("down") => Facing::Down,
        _ => Facing::North,
    }
}

pub fn on_block_entity_submit(host: &dyn Host, event: &mut BlockEntitySubmitEvent<'_>) {
    if event.block == "ae2:cable_bus" {
        crate::cable_render::submit_cable_bus(host, event);
        return;
    }

    let dim = current_dimension(host);
    let pos = arr_to_pos(event.pos);
    let facing = facing_from_state(host, event.state);
    let seed = pos.x.wrapping_mul(73856093) ^ pos.y.wrapping_mul(19349663) ^ pos.z;

    match event.block {
        "ae2:drive" => {
            let snap = {
                let Ok(guard) = universe_lock().try_read() else {
                    return;
                };
                guard.dim(&dim).and_then(|d| {
                    let drive = d.drives.get(&pos)?;
                    let leds = drive_slot_led_colors(drive, drive.powered);
                    let occupied: [bool; 10] =
                        std::array::from_fn(|i| drive.slots[i].is_some());
                    Some((leds, occupied))
                })
            };
            let Some((leds, occupied)) = snap else {
                return;
            };
            event.draw.push();
            rotate_from_north(event.draw, facing);
            let prev = event.draw.light;
            event.draw.light = 0x00F0_00F0;
            for slot_idx in 0..10 {
                let col = (slot_idx % 2) as f32;
                let row = (slot_idx / 2) as f32;
                let x0 = 4.0 + col * 5.0;
                let y0 = 12.2 - row * 2.2;
                if occupied[slot_idx] {
                    let _ = host.draw_cube(
                        event.draw,
                        [x0 - 0.3, y0 - 0.3, 0.25],
                        [x0 + 3.3, y0 + 1.3, 1.5],
                        WHITE_FACES,
                        0x2C313C,
                    );
                }
                let _ = host.draw_cube(
                    event.draw,
                    [x0 + 0.2, y0 + 0.2, 0.05],
                    [x0 + 2.8, y0 + 0.9, 0.35],
                    WHITE_FACES,
                    leds[slot_idx].argb() & 0x00FF_FFFF,
                );
            }
            event.draw.light = prev;
            event.draw.pop();
        }
        "ae2:me_chest" | "ae2:chest" => {
            let led_rgb = {
                let Ok(guard) = universe_lock().try_read() else {
                    return;
                };
                guard.dim(&dim).and_then(|d| {
                    let net = d.storage_networks.values().next()?;
                    let chest = net.chests.values().next()?;
                    let rgb = match chest.cell_led() {
                        Some(CellLedState::Empty) => 0x38FF7A,
                        Some(CellLedState::NotEmpty) => 0x4CC8FF,
                        Some(CellLedState::TypesFull) => 0xFFB32E,
                        Some(CellLedState::Full) => 0xFF364A,
                        None => 0x20242C,
                    };
                    Some(rgb)
                })
            };
            if let Some(rgb) = led_rgb {
                event.draw.push();
                rotate_from_north(event.draw, facing);
                let prev = event.draw.light;
                event.draw.light = 0x00F0_00F0;
                let _ = host.draw_cube(
                    event.draw,
                    [6.0, 10.5, 0.05],
                    [10.0, 11.7, 0.4],
                    WHITE_FACES,
                    rgb,
                );
                event.draw.light = prev;
                event.draw.pop();
            }
        }
        "ae2:inscriber" => {
            let snap = {
                let Ok(guard) = universe_lock().try_read() else {
                    return;
                };
                guard.dim(&dim).and_then(|d| {
                    let ins = d.inscribers.get(&pos)?;
                    let p = (ins.progress as f32) / (ins.max_progress.max(1) as f32);
                    let display_item = ins
                        .middle
                        .as_ref()
                        .or(ins.output.as_ref())
                        .map(domain_stack_to_horizon_stack);
                    let top_item = ins.top.as_ref().map(domain_stack_to_horizon_stack);
                    let bottom_item = ins.bottom.as_ref().map(domain_stack_to_horizon_stack);
                    Some((p, display_item, top_item, bottom_item))
                })
            };
            let Some((progress, middle_item, top_item, bottom_item)) = snap else {
                return;
            };
            let drop_t = (progress * std::f32::consts::PI).sin() * 2.5;
            event.draw.push();
            rotate_from_north(event.draw, facing);
            let _ = host.draw_cube(
                event.draw,
                [3.0, 10.5 - drop_t, 3.0],
                [13.0, 12.2 - drop_t, 13.0],
                WHITE_FACES,
                0x8FA0B8,
            );
            let _ = host.draw_cube(
                event.draw,
                [3.0, 3.8 + drop_t, 3.0],
                [13.0, 5.5 + drop_t, 13.0],
                WHITE_FACES,
                0x8FA0B8,
            );
            for (item_opt, y_blk) in [
                (top_item, (10.3 - drop_t) / 16.0),
                (middle_item, 0.5),
                (bottom_item, (5.7 + drop_t) / 16.0),
            ] {
                if let Some(st) = item_opt {
                    event.draw.push();
                    event.draw.translate([0.5, y_blk, 0.5]);
                    event.draw.rotate_about([1.0, 0.0, 0.0], 90.0, [0.0, 0.0, 0.0]);
                    event.draw.scale([0.42, 0.42, 0.42]);
                    let _ = host.draw_item(event.draw, &st, DisplayContext::Fixed, None, seed);
                    event.draw.pop();
                }
            }
            event.draw.pop();
        }
        "ae2:charger" => {
            let item_snap = {
                let Ok(guard) = universe_lock().try_read() else {
                    return;
                };
                guard.dim(&dim).and_then(|d| {
                    let c = d.chargers.get(&pos)?;
                    c.stack
                        .as_ref()
                        .map(|s| (domain_stack_to_horizon_stack(s), c.progress_mae > 0))
                })
            };
            if let Some((hstack, charging)) = item_snap {
                let deg =
                    ((event.draw.game_time as f32 + event.draw.partial) * 4.5).rem_euclid(360.0);
                event.draw.push();
                rotate_from_north(event.draw, facing);
                event.draw.translate([0.5, 0.5, 0.5]);
                event.draw.rotate_about([0.0, 1.0, 0.0], deg, [0.0, 0.0, 0.0]);
                event.draw.scale([0.55, 0.55, 0.55]);
                let prev = event.draw.light;
                if charging {
                    event.draw.light = 0x00F0_00F0;
                }
                let _ = host.draw_item(event.draw, &hstack, DisplayContext::Fixed, None, seed);
                event.draw.light = prev;
                event.draw.pop();
            }
        }
        "ae2:molecular_assembler" => {
            let active_item = {
                let Ok(guard) = universe_lock().try_read() else {
                    return;
                };
                guard.dim(&dim).and_then(|d| {
                    let ma = d.molecular_assemblers.get(&pos)?;
                    if ma.is_idle() {
                        return None;
                    }
                    ma.pending_outputs
                        .first()
                        .map(|(k, _)| HorizonItemStack::new(ae_key_id_str(k), 1))
                })
            };
            if let Some(hstack) = active_item {
                let deg =
                    ((event.draw.game_time as f32 + event.draw.partial) * 6.0).rem_euclid(360.0);
                event.draw.push();
                event.draw.translate([0.5, 0.5, 0.5]);
                event.draw.rotate_about([0.0, 1.0, 0.0], deg, [0.0, 0.0, 0.0]);
                event.draw.scale([0.48, 0.48, 0.48]);
                let prev = event.draw.light;
                event.draw.light = 0x00F0_00F0;
                let _ = host.draw_item(event.draw, &hstack, DisplayContext::Fixed, None, seed);
                event.draw.light = prev;
                event.draw.pop();
            }
        }
        "ae2:crafting_monitor" => {
            let job_snap = {
                let Ok(guard) = universe_lock().try_read() else {
                    return;
                };
                guard.dim(&dim).and_then(|d| {
                    let grid_id = d
                        .node_positions
                        .get(&pos)
                        .and_then(|nid| d.grid_graph.node(*nid))
                        .map(|n| n.grid_id);
                    let cpu_opt = grid_id
                        .and_then(|gid| d.crafting_cpus.get(&gid))
                        .and_then(|mgr| mgr.cpus.iter().find(|c| c.busy_job.is_some()));
                    let job = cpu_opt.and_then(|c| c.busy_job.as_ref())?;
                    Some((
                        ae_key_id_str(&job.target).to_owned(),
                        job.requested_amount,
                    ))
                })
            };
            if let Some((target_id, amount)) = job_snap {
                event.draw.push();
                rotate_from_north(event.draw, facing);
                let prev = event.draw.light;
                event.draw.light = 0x00F0_00F0;
                event.draw.push();
                event.draw.translate([0.5, 0.56, -0.02]);
                event.draw.rotate_about([0.0, 1.0, 0.0], 180.0, [0.0, 0.0, 0.0]);
                event.draw.scale([0.38, 0.38, 0.04]);
                let _ = host.draw_item(
                    event.draw,
                    &HorizonItemStack::new(&target_id, 1),
                    DisplayContext::Fixed,
                    None,
                    seed,
                );
                event.draw.pop();

                let label = format_compact_u128(amount);
                let w = host.text_width(&label);
                event.draw.push();
                event.draw.translate([0.5, 0.28, -0.015]);
                event.draw.rotate_about([0.0, 1.0, 0.0], 180.0, [0.0, 0.0, 0.0]);
                event.draw.scale([1.0 / 64.0, -1.0 / 64.0, 1.0 / 64.0]);
                let _ = host.draw_text(
                    event.draw,
                    &Text::legacy(&label),
                    [-w * 0.5, 0.0],
                    0xFF_FFFF,
                    true,
                    0x10_1018,
                );
                event.draw.pop();
                event.draw.light = prev;
                event.draw.pop();
            }
        }
        "ae2:controller" => {
            let state_prop = host.block_state_property(event.state, "state");
            if state_prop == Some("offline") {
                return;
            }
            let t = (event.draw.game_time as f32 + event.draw.partial) * 0.08;
            let rgb = if state_prop == Some("conflicted") {
                let pulse = ((t * 3.0).sin() * 0.5 + 0.5) * 160.0 + 95.0;
                ((pulse as u32) << 16) | (0x18 << 8) | 0x24
            } else {
                let r = ((t.sin() * 0.5 + 0.5) * 180.0 + 60.0) as u32;
                let g = (((t + 2.09).sin() * 0.5 + 0.5) * 180.0 + 60.0) as u32;
                let b = (((t + 4.18).sin() * 0.5 + 0.5) * 200.0 + 55.0) as u32;
                (r << 16) | (g << 8) | b
            };
            let prev = event.draw.light;
            event.draw.light = 0x00F0_00F0;
            // Thin emissive rail trim leaving the controller texture cleanly visible inside.
            for (from, to) in [
                ([0.0, 0.0, -0.05], [16.0, 1.1, 16.05]),
                ([0.0, 14.9, -0.05], [16.0, 16.0, 16.05]),
                ([-0.05, 1.1, -0.05], [1.1, 14.9, 1.1]),
                ([14.9, 1.1, -0.05], [16.05, 14.9, 1.1]),
                ([-0.05, 1.1, 14.9], [1.1, 14.9, 16.05]),
                ([14.9, 1.1, 14.9], [16.05, 14.9, 16.05]),
            ] {
                let _ = host.draw_cube(event.draw, from, to, WHITE_FACES, rgb);
            }
            event.draw.light = prev;
        }
        _ => {}
    }
}
