//! Deterministic Sky Stone Meteorite worldgen on new Overworld chunk loads (`meteorite_gen.rs`).
//!
//! Spawns cratered Sky Stone shells, Mysterious Cube cores (recording positions for the Meteorite
//! Compass), and biome-appropriate crater fill (`Lava`/`Water`/`Snow`/`Normal`) without holding locks
//! across `host.set_block`.

use horizon_client::mod_api::{ChunkLoadEvent, Host, NativeHeightmap};

use crate::domain::acl::engine::{BlockPos, Identifier};
use crate::domain::machines_world::{MeteoriteCraterType, plan_meteorite};
use crate::domain::world_state::universe_lock;
use crate::grid_runtime::dimension_from_key;

/// Returns whether chunk `(cx, cz)` lies on the deterministic AE2 meteorite spawn grid.
pub const fn is_meteorite_chunk(cx: i32, cz: i32) -> bool {
    cx.rem_euclid(24) == 7 && cz.rem_euclid(24) == 11
}

pub fn on_chunk_load(host: &mut dyn Host, event: &mut ChunkLoadEvent<'_>) {
    if !event.new || event.dimension != "minecraft:overworld" {
        return;
    }
    let [cx, cz] = event.chunk;
    if !is_meteorite_chunk(cx, cz) {
        return;
    }

    let dim = dimension_from_key(event.dimension);
    let already_generated = {
        let Ok(guard) = universe_lock().read() else {
            return;
        };
        guard
            .dim(&dim)
            .is_some_and(|d| d.generated_meteorite_chunks.contains_key(&(cx, cz)))
    };
    if already_generated {
        return;
    }

    let seed = host.world_seed().unwrap_or(0xAE2_26_3) as u64;
    let ox = cx * 16 + 8;
    let oz = cz * 16 + 8;
    let surface_y = host
        .surface_heights(event.dimension, &[(ox, oz)], NativeHeightmap::MotionBlockingNoLeaves)
        .ok()
        .and_then(|v| v.into_iter().next())
        .flatten()
        .unwrap_or(68)
        .clamp(28, 192);
    let biome_name = host
        .biome([ox, surface_y, oz])
        .unwrap_or_else(|| "minecraft:plains".to_owned());
    let biome = Identifier::parse(&biome_name).unwrap_or_else(|_| Identifier::unchecked("minecraft:plains"));
    let preview = plan_meteorite(seed, BlockPos::new(ox, surface_y, oz), &biome);
    let center_y = (surface_y - (preview.radius - 1)).clamp(20, 192);
    let plan = plan_meteorite(seed, BlockPos::new(ox, center_y, oz), &biome);

    // Record generated chunk + Mysterious Cube center under short write lock, then release
    {
        let Ok(mut guard) = universe_lock().write() else {
            return;
        };
        let ds = guard.dim_mut(&dim);
        ds.generated_meteorite_chunks.insert((cx, cz), true);
        if !ds.meteorite_centers.contains(&plan.cube_pos) {
            ds.meteorite_centers.push(plan.cube_pos);
        }
        guard.dirty = true;
    }

    let min_cx = cx * 16;
    let max_cx = min_cx + 15;
    let min_cz = cz * 16;
    let max_cz = min_cz + 15;

    // Carve an open tapered crater bowl within `(cx, cz)` chunk bounds outside domain locks
    if let Some(air_state) = host.default_state("minecraft:air") {
        for dy in 0..=(plan.radius + 4) {
            let cr = plan.radius + 1 + dy / 2;
            let cy = plan.origin.y + dy;
            for dx in -cr..=cr {
                let wx = plan.origin.x + dx;
                if wx < min_cx || wx > max_cx {
                    continue;
                }
                for dz in -cr..=cr {
                    let wz = plan.origin.z + dz;
                    if wz < min_cz || wz > max_cz {
                        continue;
                    }
                    if dx * dx + dz * dz <= cr * cr {
                        let _ = host.set_block(event.dimension, [wx, cy, wz], air_state, 2);
                    }
                }
            }
        }
    }

    // Place meteorite crater fill + shell blocks via Horizon host outside any domain lock
    let crater_fill = match plan.crater_type {
        MeteoriteCraterType::Lava => Some("minecraft:lava"),
        MeteoriteCraterType::Water => Some("minecraft:water"),
        MeteoriteCraterType::Snow => Some("minecraft:snow_block"),
        MeteoriteCraterType::Normal => None,
    };
    if let Some(fill_id) = crater_fill
        && let Some(fill_state) = host.default_state(fill_id)
    {
        for dx in -(plan.radius - 1)..=(plan.radius - 1) {
            let wx = plan.origin.x + dx;
            if wx < min_cx || wx > max_cx {
                continue;
            }
            for dz in -(plan.radius - 1)..=(plan.radius - 1) {
                let wz = plan.origin.z + dz;
                if wz < min_cz || wz > max_cz {
                    continue;
                }
                if dx * dx + dz * dz < (plan.radius - 1) * (plan.radius - 1) {
                    let _ = host.set_block(
                        event.dimension,
                        [wx, plan.origin.y - 1, wz],
                        fill_state,
                        2,
                    );
                }
            }
        }
    }

    for (pos, block_id) in plan.shell_positions {
        if pos.x < min_cx || pos.x > max_cx || pos.z < min_cz || pos.z > max_cz {
            continue;
        }
        if let Some(state_id) = host.default_state(block_id.as_str()) {
            let _ = host.set_block(event.dimension, [pos.x, pos.y, pos.z], state_id, 2);
        }
    }
}
