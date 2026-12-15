//! Personal Vehicle & Last-Driven Vehicle tracking + rear-bumper proximity detection.
//!
//! Verified against live `game_scarlett_master.exe` (1.0.2.1):
//! - `RVA_VEHICLE_POOL` (`0x0ABB_E8C8`): `fwPool<CVehicle>` (`+0x00` base, `+0x08` stride, `+0x10` cap, `+0x28` flags)
//! - `RVA_BLIP_POOL` (`0x07BC_6828`): `CBlip` entries (`+0x28` style == `0xD528_7ECC` Personal Vehicle, `+0x00..+0x0C` pos)
//! - `RVA_GET_PED_VEHICLE` (`0x04DD_7510`): takes `ped_handle` (`[ped + 0x9C]`), returns `CVehicle*`
//! - Rear bumper world point = `vpos + fwd * bb_min.y` (where `bb_min` is `[archetype + 0x20..0x2C]`,
//!   fallback `-2.45 m` if archetype bbox is out of expected vehicle bounds).

use std::sync::Mutex;

use crate::rva::{
    BLIP_STYLE_PERSONAL_VEHICLE, RVA_BLIP_POOL, RVA_VEHICLE_POOL, Vec3, base, entity_axes,
    entity_world_pos, is_valid_ptr, now_ms, ped_current_vehicle, rd,
};

const MAX_REAR_DIST_M: f32 = 2.65;
const MAX_LATERAL_M: f32 = 1.45;
const MAX_VERT_M: f32 = 1.65;
const MAX_VEH_SPEED_MPS: f32 = 0.85;

#[derive(Clone, Copy, Debug)]
pub struct NearbyCarTrunk {
    pub vehicle: usize,
    pub vpos: Vec3,
    /// Exact 3D world-space position on the back of the car where the floating `"Wardrobe"` prompt anchors.
    pub prompt_pos: Vec3,
    pub is_personal: bool,
    pub dist_rear: f32,
}

struct VehicleTracker {
    last_driven: usize,
    last_checked_veh: usize,
    last_veh_pos: Vec3,
    last_veh_ms: u64,
    veh_moving: bool,
}

static TRACKER: Mutex<VehicleTracker> = Mutex::new(VehicleTracker {
    last_driven: 0,
    last_checked_veh: 0,
    last_veh_pos: Vec3::ZERO,
    last_veh_ms: 0,
    veh_moving: false,
});

#[repr(C, align(16))]
struct AlignedVec4([f32; 4]);

/// Iterates all live `CVehicle*` currently allocated in `RVA_VEHICLE_POOL`.
/// Verified layout (`visf/mods/intimacy/src/rva.rs` L1778-1796):
/// `+0x00` items, `+0x08` stride, `+0x0C` count, `+0x28` gen_ptr (`u32*`), `+0x30` live mask.
fn for_each_live_vehicle(mut f: impl FnMut(usize)) {
    let b = base();
    if b == 0 {
        return;
    }
    let Some(pool) = rd::<usize>(b + RVA_VEHICLE_POOL) else {
        return;
    };
    if !is_valid_ptr(pool) {
        return;
    }
    let (Some(items), Some(stride), Some(count), Some(gen_ptr), Some(mask)) = (
        rd::<usize>(pool),
        rd::<u32>(pool + 0x08),
        rd::<u32>(pool + 0x0C),
        rd::<usize>(pool + 0x28),
        rd::<u32>(pool + 0x30),
    ) else {
        return;
    };
    if !is_valid_ptr(items) || !is_valid_ptr(gen_ptr) || stride < 0x100 || count == 0 || count > 2048 || mask == 0 {
        return;
    }
    for i in 0..(count as usize) {
        let Some(g) = rd::<u32>(gen_ptr + i * 4) else {
            break;
        };
        if (mask & !g) != 0 {
            continue;
        }
        let v = items + i * (stride as usize);
        if is_valid_ptr(v) {
            f(v);
        }
    }
}

/// Collects world positions of all active Personal Vehicle blips (`BLIP_STYLE_PERSONAL_VEHICLE`).
/// Live-proven against `game_scarlett_master.exe` 1.0.2.1 (`car-wardrobe-probe.log` L29/L35):
/// `RVA_BLIP_POOL` -> `fwPool<CBlip>`, `[cblip+0x14A] == 0`, `[cblip+0x88] == 0xD528_7ECC`,
/// coord source `[cblip+0xB0] -> vtable[+0x28](src, &mut AlignedVec4) -> u8`.
fn personal_vehicle_blip_positions() -> Vec<Vec3> {
    let mut out = Vec::new();
    let b = base();
    if b == 0 {
        return out;
    }
    let Some(pool) = rd::<usize>(b + RVA_BLIP_POOL).filter(|&p| is_valid_ptr(p)) else {
        return out;
    };
    let (Some(items), Some(flags_arr)) = (
        rd::<usize>(pool).filter(|&p| is_valid_ptr(p)),
        rd::<usize>(pool + 0x28).filter(|&p| is_valid_ptr(p)),
    ) else {
        return out;
    };
    let elem_size = rd::<u32>(pool + 0x08).unwrap_or(0) as usize;
    let cap = rd::<u32>(pool + 0x0C).unwrap_or(0).min(4096) as usize;
    let live_bit = rd::<u32>(pool + 0x30).unwrap_or(0);
    if !(0x150..=0x1000).contains(&elem_size) || live_bit == 0 {
        return out;
    }
    for i in 0..cap {
        let fl = rd::<u32>(flags_arr + i * 4).unwrap_or(0);
        if (fl & live_bit) != live_bit {
            continue;
        }
        let cblip = items + i * elem_size;
        if rd::<u8>(cblip + 0x14A).unwrap_or(1) != 0 {
            continue;
        }
        if rd::<u32>(cblip + 0x88) != Some(BLIP_STYLE_PERSONAL_VEHICLE) {
            continue;
        }
        if let Some(src) = rd::<usize>(cblip + 0xB0).filter(|&p| is_valid_ptr(p)) {
            if let Some(vt) = rd::<usize>(src).filter(|&p| is_valid_ptr(p)) {
                if let Some(get_pos_addr) = rd::<usize>(vt + 0x28).filter(|&p| is_valid_ptr(p)) {
                    let get_pos: unsafe extern "win64" fn(usize, *mut AlignedVec4) -> u8 =
                        unsafe { core::mem::transmute(get_pos_addr) };
                    let mut pos4 = AlignedVec4([0.0; 4]);
                    if unsafe { get_pos(src, &mut pos4) } != 0 {
                        let p = Vec3::new(pos4.0[0], pos4.0[1], pos4.0[2]);
                        if p.is_finite() && (p.x.abs() > 1.0 || p.y.abs() > 1.0) {
                            out.push(p);
                        }
                    }
                }
            }
        }
    }
    out
}

/// Computes a vehicle's rear bumper world point using its archetype bounding box (`m_bbMin` @ `+0x30`).
fn vehicle_rear_bumper(veh: usize) -> Option<(Vec3, Vec3, Vec3, Vec3, Vec3)> {
    let vpos = entity_world_pos(veh)?;
    let (vright, vfwd, vup) = entity_axes(veh)?;
    let mut rear_y = -2.35f32;
    if let Some(arch) = rd::<usize>(veh + 0x20) {
        if is_valid_ptr(arch) {
            if let Some(bb_min) = rd::<[f32; 3]>(arch + 0x30) {
                let y = bb_min[1];
                if y.is_finite() && (-6.5..=-0.6).contains(&y) {
                    rear_y = y;
                }
            }
        }
    }
    let rear_pos = vpos.add(vfwd.scale(rear_y));
    Some((vpos, rear_pos, vfwd, vright, vup))
}

/// Updates last-driven vehicle tracking and checks if the player is standing behind either
/// their Personal Vehicle OR their last-driven vehicle.
pub fn poll_nearby_car_trunk(ped: usize) -> Option<NearbyCarTrunk> {
    if !is_valid_ptr(ped) {
        return None;
    }

    // Check if the player is currently inside a vehicle — if so, record it as last-driven and hide prompt.
    let cur_veh = ped_current_vehicle(ped);
    if cur_veh != 0 {
        if let Ok(mut tr) = TRACKER.lock() {
            if tr.last_driven != cur_veh {
                tr.last_driven = cur_veh;
                crate::rva::log(&format!("tracked last-driven vehicle: {cur_veh:#x}"));
            }
        }
        return None;
    }

    let ppos = entity_world_pos(ped)?;
    let last_driven = TRACKER.lock().ok().map(|t| t.last_driven).unwrap_or(0);
    let pv_blips = personal_vehicle_blip_positions();

    // Candidate vehicles: last-driven vehicle (if still live) + any live vehicle matching a Personal Vehicle blip.
    let mut best: Option<NearbyCarTrunk> = None;

    for_each_live_vehicle(|veh| {
        let Some((vpos, rear_pos, vfwd, vright, vup)) = vehicle_rear_bumper(veh) else {
            return;
        };

        // Quick broadphase reject (> 12 m from vehicle center)
        if ppos.dist_2d(vpos) > 12.0 {
            return;
        }

        let is_personal = pv_blips.iter().any(|&bp| bp.dist_2d(vpos) <= 4.0);
        let is_last = veh == last_driven;
        if !is_personal && !is_last {
            return;
        }

        let rel = ppos.sub(rear_pos);
        let dz = rel.z.abs();
        let dist_rear = (rel.x * rel.x + rel.y * rel.y).sqrt();
        let lat = rel.dot(vright).abs();
        let along = rel.dot(vfwd); // negative = behind bumper, slightly positive = right against tailgate

        if dist_rear <= MAX_REAR_DIST_M
            && lat <= MAX_LATERAL_M
            && dz <= MAX_VERT_M
            && (-MAX_REAR_DIST_M..=0.85).contains(&along)
        {
            // Position the 3D floating `"Wardrobe"` prompt right on the right rear corner of the trunk/tailgate,
            // cleanly grouped with `[Tab] LOADOUT` (left), `[R] STORAGE` (upper right), and `[F] CLOSE` (lower center).
            let prompt_pos = rear_pos
                .add(vright.scale(0.55))
                .add(vfwd.scale(0.05))
                .add(vup.scale(0.18));
            let cand = NearbyCarTrunk {
                vehicle: veh,
                vpos,
                prompt_pos,
                is_personal,
                dist_rear,
            };
            if best.is_none_or(|b| cand.dist_rear < b.dist_rear) {
                best = Some(cand);
            }
        }
    });

    let cand = best?;

    // Check that the candidate vehicle is stationary (not rolling away).
    let now = now_ms();
    if let Ok(mut tr) = TRACKER.lock() {
        if tr.last_checked_veh == cand.vehicle {
            let dt_ms = now.saturating_sub(tr.last_veh_ms);
            if dt_ms >= 100 {
                let speed = cand.vpos.dist(tr.last_veh_pos) / (dt_ms as f32 * 0.001);
                tr.veh_moving = speed > MAX_VEH_SPEED_MPS;
                tr.last_veh_pos = cand.vpos;
                tr.last_veh_ms = now;
            }
        } else {
            tr.last_checked_veh = cand.vehicle;
            tr.last_veh_pos = cand.vpos;
            tr.last_veh_ms = now;
            tr.veh_moving = false;
        }
        if tr.veh_moving {
            return None;
        }
    }

    Some(cand)
}
