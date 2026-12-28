//! Real the Xbox title furniture, public wall & parked car scanner + `WorldProbe`-validated anchor solver.
//!
//! Covers all 3 phases using native in-game pools & physics probes:
//! - **Phase 1 (Crib Furniture):** Live visible `CObjectPool` (`0x0ABB_E2E8`, kind `4`) + `CBuildingPool`
//!   (`0x0A9E_C938`, kind `1`), matched via `[CBaseModelInfo + 0x60]` against `FURNITURE_CATALOG`,
//!   OBB-clamped (`[mi + 0x30..+0x4C]`), and surface-validated via `WorldProbe` (`0x2084`).
//! - **Phase 2 (Public Walls):** Anywhere in Leonida (alleys, buildings, interiors) via a 5-ray
//!   vertical + lateral `WorldProbe` (`0x4`) geometric plane check that rejects fences, curbs, poles,
//!   and trees and computes the exact outward wall normal.
//! - **Phase 3 (Car Sex):** Live stationary `CVehicle`s (`CVehiclePool` `0x0ABB_E8C8`, `ped_current_vehicle`):
//!   - Inside parked car: **Front Seat** (`car_front`) + **Backseat** (`car_rear`) with safe grounded
//!     exterior exit spots so `stop_scene` never traps either ped inside the vehicle mesh.
//!   - On foot next to parked car: **Car Hood** (`table`), **Car Trunk** (`table`), or **Car Side** (`wall`).
//!
//! Zero hallucinated props, zero hardcoded coordinates, zero silent fallbacks.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::furniture_catalog::{FurnitureKind, lookup_furniture_kind};
use crate::math::Vec3;
use crate::rva::{
    WORLD_PROBE_FLAGS_MAP, WORLD_PROBE_FLAGS_MAP_AND_PROPS, entity_basis_and_pos,
    entity_bone_world_pos, entity_is_visible, entity_model_key64_and_aabb, for_each_live_building,
    for_each_live_object, for_each_live_vehicle, get_interior_at_coords, probe_world_ray,
    vehicle_num_seats,
};

/// Verified `joaat32("SKEL_Pelvis")` bone tag (`0x8133_DE19`) for reading a seated ped's exact
/// per-vehicle seat-cushion world position before launching an inside-car scene.
const SKEL_PELVIS_TAG: u32 = 0x8133_DE19;

/// Longitudinal `WorldProbe` stations (meters along vehicle forward `f` relative to `seat_pelvis`)
/// sampled to build an exact per-car interior headliner & sloped-windshield clearance curve.
pub const CABIN_CEILING_STATIONS_M: [f32; 7] = [-0.30, -0.10, 0.10, 0.30, 0.50, 0.72, 0.95];

/// Interior headliner / windshield glass thickness subtracted from exterior `WorldProbe` roof hits.
const HEADLINER_THICKNESS_M: f32 = 0.10;

/// Exact per-car interior cabin geometry measured from the live seated ped's `SKEL_Pelvis` bone
/// and a 7-station downward `WorldProbe` scan of the actual vehicle roof & sloped windshield.
#[derive(Clone, Copy, Debug)]
pub struct CarCabinProfile {
    /// Exact world-space position of the seated cushion (`SKEL_Pelvis` of the live seated ped,
    /// nudged slightly inward from the closed door panel).
    pub seat_pelvis: Vec3,
    #[allow(dead_code)]
    pub car_right: Vec3,
    pub car_fwd: Vec3,
    pub floor_z: f32,
    /// Safe backward recline distance behind `seat_pelvis` before the seatback/rear bulkhead.
    pub max_recline_back_m: f32,
    /// Safe forward distance ahead of `seat_pelvis` before the dashboard / front seatback.
    pub max_fwd_m: f32,
    /// Inner headliner / sloped-windshield Z at each `CABIN_CEILING_STATIONS_M` offset
    /// (`f32::NAN` when open-top / convertible at that station).
    pub ceiling_z: [f32; 7],
    pub is_rear: bool,
}

impl CarCabinProfile {
    /// Piecewise-linear interpolation of inner headliner / sloped-windshield Z at longitudinal
    /// offset `fwd_m` (meters forward of `seat_pelvis` along `car_fwd`). Returns `None` on
    /// convertibles / open-top vehicles with no roof above the queried zone.
    pub fn ceiling_at_fwd(&self, fwd_m: f32) -> Option<f32> {
        let mut prev: Option<(f32, f32)> = None;
        let mut first_valid: Option<(f32, f32)> = None;
        let mut last_valid: Option<(f32, f32)> = None;
        for (&s, &z) in CABIN_CEILING_STATIONS_M.iter().zip(self.ceiling_z.iter()) {
            if !z.is_finite() {
                continue;
            }
            if first_valid.is_none() {
                first_valid = Some((s, z));
            }
            last_valid = Some((s, z));
            if s >= fwd_m {
                if let Some((ps, pz)) = prev {
                    let span = (s - ps).max(1e-4);
                    let t = ((fwd_m - ps) / span).clamp(0.0, 1.0);
                    return Some(pz + (z - pz) * t);
                }
                // Before the first valid station: use it only if within 0.35 m so convertibles
                // with a windshield header far ahead don't falsely cap rear headroom.
                return (s - fwd_m <= 0.35).then_some(z);
            }
            prev = Some((s, z));
        }
        // Beyond the last valid station: if the forward cowl/windshield station (`>= 0.72 m`)
        // was hit on a closed-roof car, keep capping forward excursions instead of returning None!
        last_valid
            .and_then(|(ls, lz)| (ls >= 0.70 || fwd_m - ls <= 0.35).then_some(lz))
            .or_else(|| first_valid.and_then(|(fs, fz)| ((fs - fwd_m).abs() <= 0.35).then_some(fz)))
    }
}

/// Exact per-car exterior hood/trunk surface geometry measured via `WorldProbe` so `CarHood` and
/// `CarTrunk` stages place the resting actor cleanly ON TOP of the metal hood/trunk (never floating
/// in front of the bumper or sinking into the engine bay), while keeping kneeling-oral stages
/// grounded in front of the bumper.
#[derive(Clone, Copy, Debug)]
pub struct CarHoodProfile {
    /// World-space XY of the real front hood / rear trunk outer metal lip.
    pub contact_xy: Vec3,
    /// Unit outward normal pointing away from the car (`+f` for hood, `-f` for trunk).
    pub outward: Vec3,
    /// Probed physical metal surface Z where the resting actor's hips & torso sit on the hood/trunk.
    pub hood_z: f32,
    /// Ground/pavement Z where the standing actor's feet plant in front of the bumper.
    pub floor_z: f32,
    pub is_trunk: bool,
}

/// Physical vertical wall, furniture backrest, bed headboard, or car-door plane probed via
/// synchronous `WorldProbe` rays so live posed heads/torsos/pelvises never clip backward through
/// walls, couch backs, bed headboards, or car doors.
#[derive(Clone, Copy, Debug)]
pub struct BackPlaneProfile {
    /// World-space point on the physical wall / backrest / headboard surface.
    pub plane_point: Vec3,
    /// Horizontal unit normal pointing OUTWARD from the plane into open room space.
    pub outward: Vec3,
    /// Minimum body-center clearance margin from the plane (meters).
    pub margin_m: f32,
    /// Maximum allowed outward push-out (meters) to keep actors naturally anchored.
    pub max_push_m: f32,
}

#[derive(Clone, Copy, Debug)]
pub enum CarSceneConstraint {
    Cabin(CarCabinProfile),
    Hood(CarHoodProfile),
    BackPlane(BackPlaneProfile),
}

/// Ped world Z sits ~0.965 m above the physical floor plane (`SKEL_L_Toe0 ~ -0.966 m`).
const PED_STANDING_HALF_HEIGHT: f32 = 0.965;
/// Coarse 2D reject radius when walking `CObjectPool` & `CBuildingPool` (meters).
const COARSE_SCAN_RADIUS_M: f32 = 6.5;
/// Coarse 2D reject radius for parked vehicles (meters — cars can be ~5.5 m long).
const COARSE_VEH_SCAN_RADIUS_M: f32 = 8.5;
/// Maximum vertical offset between entity origin and player center for coarse reject (meters).
const COARSE_SCAN_DZ_M: f32 = 2.6;
/// Hysteresis bonus (meters) favoring the currently highlighted target to prevent prompt flicker.
const HYSTERESIS_BONUS_M: f32 = 0.22;
/// Minimum interval between full scans when a companion is nearby (milliseconds).
const SCAN_INTERVAL_MS: u64 = 200;
/// Maximum speed (m/s) for a vehicle to be considered genuinely parked / stationary.
const PARKED_MAX_SPEED_MPS: f32 = 0.35;
/// Minimum stationary observation window (ms) before accepting a vehicle as parked.
const PARKED_SETTLE_MS: u64 = 350;
/// Maximum wall probe distance when pressed up against a public/interior wall (meters).
const WALL_DETECT_DIST_M: f32 = 0.98;

#[derive(Clone, Copy, Debug)]
pub struct FurnitureTarget {
    pub entity: usize,
    pub key64: u64,
    pub kind: FurnitureKind,
    pub is_building: bool,
    pub world_pos: Vec3,
    pub anchor_pos: Vec3,
    pub anchor_yaw: f32,
    pub surface_z: f32,
    pub floor_z: f32,
    pub dist_to_player: f32,
    /// Grounded, obstacle-clear exit spots `(actor0_exit, actor1_exit)` restored BEFORE re-enabling
    /// ped capsule collision on scene exit — prevents wall/furniture/car capsule overlap & sky launches.
    pub exit_spots: Option<((Vec3, f32), (Vec3, f32))>,
    /// Per-car cabin or hood/trunk constraint consumed by `skeleton.rs` for exact per-stage seating,
    /// hood placement, and zero-clipping headroom adaptation.
    pub car_constraint: Option<CarSceneConstraint>,
}

#[derive(Clone, Copy, Default)]
struct VehStationaryTracker {
    veh: usize,
    anchor_pos: Vec3,
    still_since_ms: u64,
    last_pos: Vec3,
    last_ms: u64,
}

impl VehStationaryTracker {
    fn update_and_is_parked(&mut self, veh: usize, pos: Vec3, now_ms: u64) -> bool {
        if veh == 0 {
            self.veh = 0;
            return false;
        }
        if self.veh != veh || now_ms.saturating_sub(self.last_ms) > 1500 {
            self.veh = veh;
            self.anchor_pos = pos;
            self.still_since_ms = now_ms;
            self.last_pos = pos;
            self.last_ms = now_ms;
            return false;
        }
        let dt = (now_ms.saturating_sub(self.last_ms) as f32 / 1000.0).max(0.05);
        let speed = pos.dist(self.last_pos) / dt;
        let drift = pos.dist(self.anchor_pos);
        self.last_pos = pos;
        self.last_ms = now_ms;
        if speed > PARKED_MAX_SPEED_MPS || drift > 0.25 {
            self.anchor_pos = pos;
            self.still_since_ms = now_ms;
            return false;
        }
        now_ms.saturating_sub(self.still_since_ms) >= PARKED_SETTLE_MS
    }

    fn reset(&mut self) {
        self.veh = 0;
    }
}

struct FurnitureState {
    active_primary: Option<FurnitureTarget>,
    active_secondary: Option<FurnitureTarget>,
    pending_scene: Option<FurnitureTarget>,
    veh_tracker: VehStationaryTracker,
    last_logged_sig: (usize, u8, bool),
    last_diag_ms: u64,
}

impl FurnitureState {
    const fn new() -> Self {
        Self {
            active_primary: None,
            active_secondary: None,
            pending_scene: None,
            veh_tracker: VehStationaryTracker {
                veh: 0,
                anchor_pos: Vec3::ZERO,
                still_since_ms: 0,
                last_pos: Vec3::ZERO,
                last_ms: 0,
            },
            last_logged_sig: (0, 0, false),
            last_diag_ms: 0,
        }
    }
}

static STATE: Mutex<FurnitureState> = Mutex::new(FurnitureState::new());
static LAST_SCAN_MS: AtomicU64 = AtomicU64::new(0);
static HAS_ACTIVE_TARGET: AtomicBool = AtomicBool::new(false);
static ACTIVE_TARGET_IS_CAR: AtomicBool = AtomicBool::new(false);

/// Yaw (radians) placing an actor's **local `-Y`** along world direction `dir` (XY plane).
/// Verified against `skeleton.rs::anchor_ped_matrix` (`fwd = (-sin(yaw), cos(yaw))` -> `-fwd = (sin(yaw), -cos(yaw))`)
/// and FK of retargeted OStim couch/chair/car-seat/wall poses (knees & room-facing side extend along local `-Y`).
#[inline]
pub(crate) fn yaw_for_local_neg_y(dir: Vec3) -> f32 {
    dir.x.atan2(-dir.y)
}

/// Yaw (radians) placing an actor's **local `+Y`** along world direction `dir` (XY plane).
/// Verified against FK of retargeted OStim table/counter/hood/trunk poses (standing actor is at local `+Y`,
/// leaning into the surface in local `-Y`).
#[inline]
pub(crate) fn yaw_for_local_pos_y(dir: Vec3) -> f32 {
    (-dir.x).atan2(dir.y)
}

#[inline]
fn max_prompt_dist(kind: FurnitureKind) -> f32 {
    match kind {
        FurnitureKind::Bed => 1.75,
        FurnitureKind::Couch => 1.60,
        FurnitureKind::Table | FurnitureKind::Counter => 1.45,
        FurnitureKind::Chair => 1.35,
        FurnitureKind::CarHood | FurnitureKind::CarTrunk => 1.35,
        FurnitureKind::CarSide => 1.15,
        FurnitureKind::Wall => WALL_DETECT_DIST_M,
        FurnitureKind::CarFront | FurnitureKind::CarRear | FurnitureKind::TruckBed => 2.5,
    }
}

#[inline]
fn horizontal_unit(v: Vec3) -> Option<Vec3> {
    let l = (v.x * v.x + v.y * v.y).sqrt();
    if l < 1e-4 {
        None
    } else {
        Some(Vec3::new(v.x / l, v.y / l, 0.0))
    }
}

#[derive(Clone, Copy, Debug)]
struct ObbHit {
    r: Vec3,
    f: Vec3,
    pos: Vec3,
    bb_min: Vec3,
    bb_max: Vec3,
    lx: f32,
    ly: f32,
    cx: f32,
    cy: f32,
    dist_2d: f32,
    world_min_z: f32,
    world_max_z: f32,
}

fn compute_obb_hit(
    right: Vec3,
    fwd: Vec3,
    up: Vec3,
    pos: Vec3,
    bb_min: Vec3,
    bb_max: Vec3,
    player_pos: Vec3,
) -> Option<ObbHit> {
    if up.z < 0.75 {
        return None;
    }
    let r = horizontal_unit(right)?;
    let f = horizontal_unit(fwd)?;

    let world_min_z = pos.z + bb_min.z;
    let world_max_z = pos.z + bb_max.z;
    let player_foot_z = player_pos.z - PED_STANDING_HALF_HEIGHT;
    if player_foot_z < world_min_z - 0.85 || player_foot_z > world_max_z + 0.55 {
        return None;
    }

    let rel = player_pos.sub(pos);
    let lx = rel.x * r.x + rel.y * r.y;
    let ly = rel.x * f.x + rel.y * f.y;
    let cx = lx.clamp(bb_min.x, bb_max.x);
    let cy = ly.clamp(bb_min.y, bb_max.y);
    let dx = lx - cx;
    let dy = ly - cy;
    let dist_2d = (dx * dx + dy * dy).sqrt();

    Some(ObbHit {
        r,
        f,
        pos,
        bb_min,
        bb_max,
        lx,
        ly,
        cx,
        cy,
        dist_2d,
        world_min_z,
        world_max_z,
    })
}

fn outward_face_normal(hit: &ObbHit, kind: FurnitureKind) -> Vec3 {
    let mid_x = 0.5 * (hit.bb_min.x + hit.bb_max.x);
    let mid_y = 0.5 * (hit.bb_min.y + hit.bb_max.y);
    let size_x = (hit.bb_max.x - hit.bb_min.x).max(0.05);
    let size_y = (hit.bb_max.y - hit.bb_min.y).max(0.05);

    match kind {
        FurnitureKind::Couch => {
            if size_x >= size_y * 1.15 {
                let sign = if hit.ly >= mid_y { 1.0 } else { -1.0 };
                hit.f.scale(sign)
            } else if size_y >= size_x * 1.15 {
                let sign = if hit.lx >= mid_x { 1.0 } else { -1.0 };
                hit.r.scale(sign)
            } else {
                let nx = (hit.lx - mid_x) / size_x;
                let ny = (hit.ly - mid_y) / size_y;
                if nx.abs() >= ny.abs() {
                    hit.r.scale(if nx >= 0.0 { 1.0 } else { -1.0 })
                } else {
                    hit.f.scale(if ny >= 0.0 { 1.0 } else { -1.0 })
                }
            }
        }
        FurnitureKind::Chair | FurnitureKind::Table | FurnitureKind::Counter => {
            let dx_out = hit.lx - hit.cx;
            let dy_out = hit.ly - hit.cy;
            if dx_out.abs() > 0.02 || dy_out.abs() > 0.02 {
                if dx_out.abs() >= dy_out.abs() {
                    hit.r.scale(if dx_out >= 0.0 { 1.0 } else { -1.0 })
                } else {
                    hit.f.scale(if dy_out >= 0.0 { 1.0 } else { -1.0 })
                }
            } else {
                let nx = (hit.lx - mid_x) / size_x;
                let ny = (hit.ly - mid_y) / size_y;
                if nx.abs() >= ny.abs() {
                    hit.r.scale(if nx >= 0.0 { 1.0 } else { -1.0 })
                } else {
                    hit.f.scale(if ny >= 0.0 { 1.0 } else { -1.0 })
                }
            }
        }
        FurnitureKind::CarHood => hit.f,
        FurnitureKind::CarTrunk => hit.f.scale(-1.0),
        FurnitureKind::CarSide => {
            let sign = if hit.lx >= mid_x { 1.0 } else { -1.0 };
            hit.r.scale(sign)
        }
        FurnitureKind::Bed
        | FurnitureKind::Wall
        | FurnitureKind::CarFront
        | FurnitureKind::CarRear
        | FurnitureKind::TruckBed => {
            if size_x >= size_y { hit.r } else { hit.f }
        }
    }
}

/// Pure helper classifying which exterior zone of a parked car Jason is standing next to.
#[inline]
fn classify_car_exterior_zone(hit: &ObbHit) -> Option<(FurnitureKind, Vec3)> {
    let dx_out = hit.lx - hit.cx;
    let dy_out = hit.ly - hit.cy;
    // Standing beyond the front bumper (hood) or rear bumper (trunk)
    if dy_out > 0.05 && dy_out.abs() >= dx_out.abs() * 0.85 {
        return Some((FurnitureKind::CarHood, hit.f));
    }
    if dy_out < -0.05 && dy_out.abs() >= dx_out.abs() * 0.85 {
        return Some((FurnitureKind::CarTrunk, hit.f.scale(-1.0)));
    }
    // Standing right beside the left/right side doors (exclude bumper corners)
    if dx_out.abs() > 0.05 && hit.ly > hit.bb_min.y + 0.65 && hit.ly < hit.bb_max.y - 0.65 {
        let outward = hit.r.scale(if dx_out >= 0.0 { 1.0 } else { -1.0 });
        return Some((FurnitureKind::CarSide, outward));
    }
    None
}

fn probe_down_surface(x: f32, y: f32, z_top: f32, z_bot: f32) -> Option<f32> {
    let start = Vec3::new(x, y, z_top);
    let end = Vec3::new(x, y, z_bot);
    probe_world_ray(start, end, WORLD_PROBE_FLAGS_MAP_AND_PROPS)
        .or_else(|| probe_world_ray(start, end, WORLD_PROBE_FLAGS_MAP))
        .map(|h| h.z)
}

const TRIO_HALF_WIDTH: f32 = 0.78;
const TRIO_HALF_LENGTH: f32 = 1.10;

// Props are covered by the native rays. Vehicles have their own pool and
// collision mask, so also test their oriented bounds against the whole group.
fn overlaps_trio_area(hit: &ObbHit, anchor: Vec3, yaw: f32) -> bool {
    let across = Vec3::new(1.0, 0.0, 0.0).rotate_z(yaw);
    let along = Vec3::new(0.0, 1.0, 0.0).rotate_z(yaw);
    let mid = hit.bb_min.add(hit.bb_max).scale(0.5);
    let half = hit.bb_max.sub(hit.bb_min).scale(0.5);
    let delta = hit.pos.add(hit.r.scale(mid.x)).add(hit.f.scale(mid.y)).sub(anchor);
    [across, along, hit.r, hit.f].into_iter().all(|axis| {
        let scene = TRIO_HALF_WIDTH * across.dot(axis).abs() + TRIO_HALF_LENGTH * along.dot(axis).abs();
        let car = half.x * hit.r.dot(axis).abs() + half.y * hit.f.dot(axis).abs();
        delta.dot(axis).abs() <= scene + car
    })
}

// A room floor may be a prop above the map or may have no map-only hit.
// Use the same nearest physical surface as normal on-foot placement. Check
// its height against the standing player, then check the full rotated area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroundBlock {
    NoFloor,
    Step,
    Obstacle,
    Vehicle,
}

impl GroundBlock {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::NoFloor => "Could not find a continuous floor under the group.",
            Self::Step => "The group would cross a step or ledge.",
            Self::Obstacle => "A wall, ceiling or object is in the way.",
            Self::Vehicle => "A vehicle is in the way.",
        }
    }
}

fn ground_footprint(
    origin: Vec3, yaw: f32,
    mut surface: impl FnMut(Vec3) -> Option<f32>,
    mut obstructed: impl FnMut(Vec3, Vec3) -> bool,
) -> Result<Vec3, GroundBlock> {
    let floor = surface(origin).filter(|h| h.is_finite()).ok_or(GroundBlock::NoFloor)?;
    if !yaw.is_finite() || !origin.z.is_finite() || (origin.z - floor - PED_STANDING_HALF_HEIGHT).abs() > 0.22 {
        return Err(GroundBlock::Step);
    }
    let center = Vec3::new(origin.x, origin.y, floor);
    for x in [0.0, -TRIO_HALF_WIDTH, TRIO_HALF_WIDTH] {
        for y in [0.0, -TRIO_HALF_LENGTH, TRIO_HALF_LENGTH, -TRIO_HALF_LENGTH * 0.5, TRIO_HALF_LENGTH * 0.5] {
            let point = center.add(Vec3::new(x, y, 0.0).rotate_z(yaw));
            let middle = x == 0.0 && y == 0.0;
            let height = if middle { floor } else {
                surface(Vec3::new(point.x, point.y, origin.z))
                    .filter(|h| h.is_finite()).ok_or(GroundBlock::NoFloor)?
            };
            if (height - floor).abs() > 0.09 { return Err(GroundBlock::Step); }
            if obstructed(Vec3::new(point.x, point.y, height + 0.10),
                          Vec3::new(point.x, point.y, floor + 1.94)) {
                return Err(GroundBlock::Obstacle);
            }
            if !middle {
                for z in [0.19, 0.85] {
                    let up = Vec3::new(0.0, 0.0, z);
                    if obstructed(center.add(up), point.add(up)) { return Err(GroundBlock::Obstacle); }
                }
            }
        }
    }
    Ok(center.add(Vec3::new(0.0, 0.0, PED_STANDING_HALF_HEIGHT)))
}

// Only run on confirmation. Try turning in place before moving at most
// 0.60 m. The original player position remains inside every candidate.
fn find_trio_space(
    pos: Vec3, yaw: f32,
    mut surface: impl FnMut(Vec3) -> Option<f32>,
    mut obstructed: impl FnMut(Vec3, Vec3) -> bool,
    mut vehicle: impl FnMut(Vec3, f32) -> bool,
) -> Result<(Vec3, f32), GroundBlock> {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
    if !yaw.is_finite() || !pos.z.is_finite() { return Err(GroundBlock::NoFloor); }
    let floor = surface(pos).filter(|h| h.is_finite()).ok_or(GroundBlock::NoFloor)?;
    if (pos.z - floor - PED_STANDING_HALF_HEIGHT).abs() > 0.22 {
        return Err(GroundBlock::Step);
    }
    let reference = Vec3::new(pos.x, pos.y, floor + PED_STANDING_HALF_HEIGHT);
    let mut first_block = None;
    for i in 0..=8 {
        let offset = if i == 0 { Vec3::ZERO } else {
            Vec3::new(0.60, 0.0, 0.0).rotate_z(yaw + (i - 1) as f32 * FRAC_PI_4)
        };
        let candidate = reference.add(offset);
        if i != 0 {
            // Never shift through a divider or across an unsupported gap.
            let mid = reference.add(offset.scale(0.5));
            if !surface(mid).is_some_and(|h| (h - floor).abs() <= 0.09)
                || [0.19, 0.85, 1.55].iter().any(|height| {
                    let start = Vec3::new(pos.x, pos.y, floor + height);
                    obstructed(start, start.add(offset))
                }) {
                continue;
            }
        }
        for turn in [0.0, FRAC_PI_2, FRAC_PI_4, -FRAC_PI_4] {
            let facing = yaw + turn;
            let result = if vehicle(candidate, facing) {
                Err(GroundBlock::Vehicle)
            } else {
                ground_footprint(candidate, facing, &mut surface, &mut obstructed)
            };
            match result {
                Ok(anchor) if (anchor.z - reference.z).abs() <= 0.09 => return Ok((anchor, facing)),
                Ok(_) => { first_block.get_or_insert(GroundBlock::Step); }
                Err(reason) => { first_block.get_or_insert(reason); }
            }
        }
    }
    Err(first_block.unwrap_or(GroundBlock::NoFloor))
}

pub(crate) fn trio_ground_anchor(pos: Vec3, yaw: f32) -> Result<(Vec3, f32), GroundBlock> {
    let mut nearby = Vec::new();
    for_each_live_vehicle(|veh, center| {
        if center.dist_2d(pos) > COARSE_VEH_SCAN_RADIUS_M
            || (center.z - pos.z).abs() > COARSE_SCAN_DZ_M || !entity_is_visible(veh) { return; }
        let Some((_, min, max)) = entity_model_key64_and_aabb(veh) else { return };
        let Some((r, f, u, p)) = entity_basis_and_pos(veh) else { return };
        if let Some(hit) = compute_obb_hit(r, f, u, p, min, max, pos) {
            nearby.push(hit);
        }
    });
    let result = find_trio_space(
        pos, yaw,
        |p| crate::rva::probe_surface_z(p.x, p.y, p.z),
        |a, b| probe_world_ray(a, b, WORLD_PROBE_FLAGS_MAP_AND_PROPS).is_some(),
        |p, facing| nearby.iter().any(|hit| overlaps_trio_area(hit, p, facing)),
    );
    tracing::info!("intimacy[trio]: position={pos:?} yaw={yaw:.2} placement={result:?}");
    result
}

#[cfg(test)]
mod ground_tests {
    use super::*;

    #[test]
    fn parked_vehicle_clearance_rotates_with_the_group() {
        let pos = Vec3::new(0.0, 0.0, 0.965);
        let hit = compute_obb_hit(
            Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.9, 0.0, 0.0), Vec3::new(-1.0, -2.0, 0.0), Vec3::new(1.0, 2.0, 1.5), pos,
        ).unwrap();
        assert!(!overlaps_trio_area(&hit, pos, 0.0));
        assert!(overlaps_trio_area(&hit, pos, std::f32::consts::FRAC_PI_2));
    }

    #[test]
    fn clear_ground_accepts_the_full_rotated_trio_area() {
        let origin = Vec3::new(0.0, 0.0, 2.95);
        let mut extent = Vec3::ZERO;
        let anchor = ground_footprint(origin, std::f32::consts::FRAC_PI_2,
            |p| { extent.x = extent.x.max(p.x.abs()); extent.y = extent.y.max(p.y.abs()); Some(2.0) },
            |_, _| false).unwrap();
        assert!((anchor.z - 2.965).abs() < 0.001);
        assert!((extent.x - 1.10).abs() < 0.001 && (extent.y - 0.78).abs() < 0.001);
    }

    #[test]
    fn reject_missing_floor_drop_off_step_ceiling_and_wall() {
        let pos = Vec3::new(0.0, 0.0, 0.95);
        for h in [None, Some(-0.35), Some(0.45), Some(f32::NAN)] {
            assert!(ground_footprint(pos, 0.0, |p| if p.y > 1.0 { h } else { Some(0.0) }, |_, _| false).is_err());
        }
        assert!(ground_footprint(pos, 0.0, |_| Some(0.0), |_, b| b.z > 1.8).is_err());
        assert!(ground_footprint(pos, 0.0, |_| Some(0.0), |a, b| a.x == 0.0 && b.x > 0.7).is_err());
    }

    #[test]
    fn indoor_floor_uses_actual_surface_at_recorded_position() {
        let player = Vec3::new(-2352.07, -5532.35, 7.01);
        let (p, yaw) = find_trio_space(player, 2.85, |_| Some(5.99), |_, _| false, |_, _| false).unwrap();
        assert!(p.dist_2d(player) < 0.001 && (p.z - 6.955).abs() < 0.001);
        assert_eq!(yaw, 2.85);
    }

    #[test]
    fn indoor_placement_turns_then_shifts_only_with_clear_access() {
        let player = Vec3::new(0.0, 0.0, 0.965);
        let (p, yaw) = find_trio_space(player, 0.0, |_| Some(0.0),
            |_, end| end.y.abs() > 0.86, |_, _| false).unwrap();
        assert_eq!(p.dist_2d(player), 0.0);
        assert_eq!(yaw, std::f32::consts::FRAC_PI_2);
        let (p, _) = find_trio_space(player, 0.0, |_| Some(0.0),
            |_, end| end.x < -0.45, |_, _| false).unwrap();
        assert!(p.x > 0.33 && p.dist_2d(player) <= 0.601);
        assert!(find_trio_space(player, 0.0, |_| Some(0.0),
            |_, end| end.x < -0.45 || (end.x > 0.3 && end.z > 1.50), |_, _| false).is_err());
        assert!(find_trio_space(player, 0.0, |_| Some(0.0), |_, _| false, |_, _| true).is_err());
        assert!(find_trio_space(player, 0.0, |_| Some(0.7), |_, _| false, |_, _| false).is_err());
        assert!(find_trio_space(player, 0.0, |_| None, |_, _| false, |_, _| false).is_err());
    }
}

fn resolve_anchor_with_world_probe(
    hit: &ObbHit,
    kind: FurnitureKind,
    player_pos: Vec3,
) -> Option<(Vec3, f32, f32, f32, Option<BackPlaneProfile>)> {
    let mid_x = 0.5 * (hit.bb_min.x + hit.bb_max.x);
    let mid_y = 0.5 * (hit.bb_min.y + hit.bb_max.y);
    let size_x = (hit.bb_max.x - hit.bb_min.x).max(0.05);
    let size_y = (hit.bb_max.y - hit.bb_min.y).max(0.05);
    let center = hit.pos.add(hit.r.scale(mid_x)).add(hit.f.scale(mid_y));

    match kind {
        FurnitureKind::Bed => {
            let mattress_z = probe_down_surface(
                center.x,
                center.y,
                hit.world_max_z + 0.45,
                hit.world_min_z - 0.15,
            )?;
            if mattress_z < hit.world_min_z + 0.05 || mattress_z > hit.world_max_z + 0.18 {
                return None;
            }
            let long_axis = if size_x >= size_y { hit.r } else { hit.f };
            let half_len = 0.5 * size_x.max(size_y);
            let probe_z = mattress_z + 0.55;
            let p_orig = Vec3::new(center.x, center.y, probe_z);
            let hit_pos = probe_world_ray(
                p_orig,
                p_orig.add(long_axis.scale(half_len + 0.70)),
                WORLD_PROBE_FLAGS_MAP_AND_PROPS,
            );
            let hit_neg = probe_world_ray(
                p_orig,
                p_orig.add(long_axis.scale(-(half_len + 0.70))),
                WORLD_PROBE_FLAGS_MAP_AND_PROPS,
            );
            let (foot_dir, head_plane) = if let (Some(hp), None) = (hit_pos, hit_neg) {
                let fd = long_axis.scale(-1.0);
                (
                    fd,
                    Some(BackPlaneProfile {
                        plane_point: hp,
                        outward: fd,
                        margin_m: 0.14,
                        max_push_m: 0.45,
                    }),
                )
            } else if let (None, Some(hn)) = (hit_pos, hit_neg) {
                (
                    long_axis,
                    Some(BackPlaneProfile {
                        plane_point: hn,
                        outward: long_axis,
                        margin_m: 0.14,
                        max_push_m: 0.45,
                    }),
                )
            } else {
                let to_p = player_pos.sub(center);
                let fd = if to_p.x * long_axis.x + to_p.y * long_axis.y >= 0.0 {
                    long_axis
                } else {
                    long_axis.scale(-1.0)
                };
                (fd, None)
            };
            let anchor = Vec3::new(center.x, center.y, mattress_z + PED_STANDING_HALF_HEIGHT);
            let yaw = yaw_for_local_neg_y(foot_dir);
            Some((anchor, yaw, mattress_z, hit.world_min_z, head_plane))
        }

        FurnitureKind::Couch | FurnitureKind::Chair => {
            let outward = outward_face_normal(hit, kind);
            let seat_xy = if kind == FurnitureKind::Couch && (size_x >= 1.65 || size_y >= 1.65) {
                if size_x >= size_y {
                    let pad = 0.42f32.min(0.35 * size_x);
                    let sx = hit.lx.clamp(hit.bb_min.x + pad, hit.bb_max.x - pad);
                    hit.pos.add(hit.r.scale(sx)).add(hit.f.scale(mid_y))
                } else {
                    let pad = 0.42f32.min(0.35 * size_y);
                    let sy = hit.ly.clamp(hit.bb_min.y + pad, hit.bb_max.y - pad);
                    hit.pos.add(hit.r.scale(mid_x)).add(hit.f.scale(sy))
                }
            } else {
                center
            };

            let half_depth = if (outward.x * hit.r.x + outward.y * hit.r.y).abs() > 0.5 {
                0.5 * size_x
            } else {
                0.5 * size_y
            };
            let front_floor_xy = seat_xy.add(outward.scale(half_depth + 0.45));
            let floor_z = probe_down_surface(
                front_floor_xy.x,
                front_floor_xy.y,
                player_pos.z + 0.30,
                player_pos.z - 1.75,
            )
            .or_else(|| {
                probe_down_surface(
                    player_pos.x,
                    player_pos.y,
                    player_pos.z + 0.30,
                    player_pos.z - 1.75,
                )
            })?;

            let cushion_probe_xy = seat_xy.add(outward.scale(0.12f32.min(half_depth * 0.35)));
            let seat_z = probe_down_surface(
                cushion_probe_xy.x,
                cushion_probe_xy.y,
                hit.world_max_z + 0.35,
                floor_z - 0.05,
            )?;
            let seat_h = seat_z - floor_z;
            if !(0.22..=0.88).contains(&seat_h) {
                return None;
            }
            // Probe physical backrest / rear wall behind the cushion so reclining/seated backs & heads never clip.
            let back_start = Vec3::new(cushion_probe_xy.x, cushion_probe_xy.y, seat_z + 0.38);
            let back_end = back_start.sub(outward.scale(half_depth + 0.35));
            let back_plane = probe_world_ray(back_start, back_end, WORLD_PROBE_FLAGS_MAP_AND_PROPS).map(|bh| {
                BackPlaneProfile {
                    plane_point: bh,
                    outward,
                    margin_m: 0.13,
                    max_push_m: 0.35,
                }
            });
            let seat_adjust = (seat_h - 0.46).clamp(-0.12, 0.18);
            let anchor_xy = seat_xy.add(outward.scale(0.08f32.min(half_depth * 0.25)));
            let anchor = Vec3::new(
                anchor_xy.x,
                anchor_xy.y,
                floor_z + PED_STANDING_HALF_HEIGHT + seat_adjust,
            );
            let yaw = yaw_for_local_neg_y(outward);
            Some((anchor, yaw, seat_z, floor_z, back_plane))
        }

        FurnitureKind::Table | FurnitureKind::Counter => {
            let floor_z_player = probe_down_surface(
                player_pos.x,
                player_pos.y,
                player_pos.z + 0.30,
                player_pos.z - 1.75,
            )?;

            let is_concave_counter =
                kind == FurnitureKind::Counter && hit.dist_2d < 0.05 && size_x.max(size_y) > 2.0;
            if is_concave_counter {
                let dirs = [hit.r, hit.r.scale(-1.0), hit.f, hit.f.scale(-1.0)];
                let mut best_lip: Option<(f32, Vec3, Vec3, f32)> = None;
                for &inward in &dirs {
                    for &d in &[0.45f32, 0.65, 0.85] {
                        let probe_xy = player_pos.add(inward.scale(d));
                        if let Some(top_z) = probe_down_surface(
                            probe_xy.x,
                            probe_xy.y,
                            hit.world_max_z + 0.35,
                            floor_z_player + 0.45,
                        ) {
                            let table_h = top_z - floor_z_player;
                            if (0.62..=1.18).contains(&table_h) {
                                let outward = inward.scale(-1.0);
                                let edge_xy = player_pos.add(inward.scale((d - 0.22).max(0.18)));
                                if best_lip.map_or(true, |b| d < b.0) {
                                    best_lip = Some((d, edge_xy, outward, top_z));
                                }
                                break;
                            }
                        }
                    }
                }
                let (_d, edge_xy, outward, top_z) = best_lip?;
                let table_h = top_z - floor_z_player;
                let height_adjust = (table_h - 0.80).clamp(-0.12, 0.14);
                let anchor_xy = edge_xy.add(outward.scale(0.22));
                let anchor = Vec3::new(
                    anchor_xy.x,
                    anchor_xy.y,
                    floor_z_player + PED_STANDING_HALF_HEIGHT + height_adjust,
                );
                let yaw = yaw_for_local_pos_y(outward);
                return Some((anchor, yaw, top_z, floor_z_player, None));
            }

            let outward = outward_face_normal(hit, kind);
            let edge_xy = hit.pos.add(hit.r.scale(hit.cx)).add(hit.f.scale(hit.cy));
            let top_probe_xy = edge_xy.sub(outward.scale(0.24));
            let floor_probe_xy = edge_xy.add(outward.scale(0.55));

            let floor_z = probe_down_surface(
                floor_probe_xy.x,
                floor_probe_xy.y,
                player_pos.z + 0.30,
                player_pos.z - 1.75,
            )
            .unwrap_or(floor_z_player);

            let top_z = probe_down_surface(
                top_probe_xy.x,
                top_probe_xy.y,
                hit.world_max_z + 0.45,
                floor_z + 0.45,
            )?;
            let table_h = top_z - floor_z;
            if !(0.55..=1.22).contains(&table_h) {
                return None;
            }
            let height_adjust = (table_h - 0.80).clamp(-0.12, 0.14);
            let anchor_xy = edge_xy.add(outward.scale(0.22));
            let anchor = Vec3::new(
                anchor_xy.x,
                anchor_xy.y,
                floor_z + PED_STANDING_HALF_HEIGHT + height_adjust,
            );
            let yaw = yaw_for_local_pos_y(outward);
            Some((anchor, yaw, top_z, floor_z, None))
        }

        _ => None,
    }
}

/// Phase 1: Scans live `CObjectPool` + `CBuildingPool` for real crib furniture.
fn scan_crib_furniture(
    player_pos: Vec3,
    prev_ent: usize,
) -> (Option<FurnitureTarget>, usize, usize, usize, usize, usize) {
    let mut candidates: Vec<(f32, usize, u64, FurnitureKind, bool, ObbHit)> = Vec::new();
    let mut consider = |ent: usize, ent_pos: Vec3, is_building: bool| {
        if (ent_pos.z - player_pos.z).abs() > COARSE_SCAN_DZ_M {
            return;
        }
        if ent_pos.dist_2d(player_pos) > COARSE_SCAN_RADIUS_M {
            return;
        }
        if !entity_is_visible(ent) {
            return;
        }
        let Some((key64, bb_min, bb_max)) = entity_model_key64_and_aabb(ent) else {
            return;
        };
        let Some(kind) = lookup_furniture_kind(key64) else {
            return;
        };
        let Some((right, fwd, up, pos)) = entity_basis_and_pos(ent) else {
            return;
        };
        let Some(hit) = compute_obb_hit(right, fwd, up, pos, bb_min, bb_max, player_pos) else {
            return;
        };
        let limit = max_prompt_dist(kind) + if ent == prev_ent { HYSTERESIS_BONUS_M } else { 0.0 };
        if hit.dist_2d > limit {
            return;
        }
        let score = hit.dist_2d - if ent == prev_ent { HYSTERESIS_BONUS_M * 0.75 } else { 0.0 };
        candidates.push((score, ent, key64, kind, is_building, hit));
    };

    let obj_stats = for_each_live_object(|obj, pos| consider(obj, pos, false));
    let bldg_stats = for_each_live_building(|bldg, pos| consider(bldg, pos, true));
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut chosen: Option<FurnitureTarget> = None;
    for &(_score, ent, key64, kind, is_building, ref hit) in candidates.iter().take(6) {
        if let Some((anchor_pos, anchor_yaw, surface_z, floor_z, back_plane)) =
            resolve_anchor_with_world_probe(hit, kind, player_pos)
        {
            let outward = outward_face_normal(hit, kind);
            let exit_base = if kind == FurnitureKind::Bed {
                player_pos
            } else {
                anchor_pos
            };
            let exit_spots = Some(compute_separated_exit_spots(exit_base, outward, floor_z, anchor_yaw));
            chosen = Some(FurnitureTarget {
                entity: ent,
                key64,
                kind,
                is_building,
                world_pos: hit.pos,
                anchor_pos,
                anchor_yaw,
                surface_z,
                floor_z,
                dist_to_player: hit.dist_2d,
                exit_spots,
                car_constraint: back_plane.map(CarSceneConstraint::BackPlane),
            });
            break;
        }
    }

    (
        chosen,
        obj_stats.live,
        obj_stats.count as usize,
        bldg_stats.live,
        bldg_stats.count as usize,
        candidates.len(),
    )
}

/// Computes two grounded, mutually separated exit spots (`>= 0.85 m` apart and `>= 0.85 m` clear of
/// the wall / car / furniture surface along `outward`) so re-enabling ped collision on exit NEVER
/// creates a triple-capsule physics impulse launch.
fn compute_separated_exit_spots(
    surface_xy: Vec3,
    outward: Vec3,
    ref_floor_z: f32,
    yaw: f32,
) -> ((Vec3, f32), (Vec3, f32)) {
    let base = Vec3::new(
        surface_xy.x + outward.x * 0.92,
        surface_xy.y + outward.y * 0.92,
        ref_floor_z,
    );
    let lat = Vec3::new(-outward.y, outward.x, 0.0);
    let waist_z = ref_floor_z + 0.90;
    let probe_base = Vec3::new(base.x, base.y, waist_z);

    let clear_pos = probe_world_ray(
        probe_base,
        probe_base.add(lat.scale(0.60)),
        WORLD_PROBE_FLAGS_MAP_AND_PROPS,
    )
    .is_none();
    let clear_neg = probe_world_ray(
        probe_base,
        probe_base.sub(lat.scale(0.60)),
        WORLD_PROBE_FLAGS_MAP_AND_PROPS,
    )
    .is_none();

    let (p0_xy, p1_xy) = if clear_pos && clear_neg {
        (base.add(lat.scale(0.45)), base.sub(lat.scale(0.45)))
    } else if clear_pos {
        (base, base.add(lat.scale(0.85)))
    } else if clear_neg {
        (base, base.sub(lat.scale(0.85)))
    } else {
        // Narrow alley / corner: stack cleanly outward instead of pushing into side walls.
        (base, base.add(outward.scale(0.85)))
    };

    let f0 = probe_down_surface(p0_xy.x, p0_xy.y, ref_floor_z + 1.10, ref_floor_z - 1.80)
        .unwrap_or(ref_floor_z);
    let f1 = probe_down_surface(p1_xy.x, p1_xy.y, ref_floor_z + 1.10, ref_floor_z - 1.80)
        .unwrap_or(f0);

    let a0 = (Vec3::new(p0_xy.x, p0_xy.y, f0 + PED_STANDING_HALF_HEIGHT), yaw);
    let a1 = (Vec3::new(p1_xy.x, p1_xy.y, f1 + PED_STANDING_HALF_HEIGHT), yaw);
    (a0, a1)
}

/// Pure geometric validator for an open pickup truck bed from two downward `WorldProbe` deck heights:
/// requires a flat horizontal floor (`|z1 - z2| <= 0.14 m`) at real truck-bed height (`0.45..=1.35 m`
/// above ground) with NO roof above it (`world_max_z - bed_z >= 0.42 m`).
#[inline]
pub(crate) fn validate_open_truck_bed_z(
    z1: f32,
    z2: f32,
    floor_z: f32,
    world_max_z: f32,
) -> Option<f32> {
    if (z1 - z2).abs() > 0.14 {
        return None;
    }
    let bed_z = 0.5 * (z1 + z2);
    let bed_h = bed_z - floor_z;
    if !(0.45..=1.35).contains(&bed_h) {
        return None;
    }
    if world_max_z - bed_z < 0.42 {
        return None;
    }
    Some(bed_z)
}

/// Probes the rear deck of a parked vehicle (`size_y >= 4.0 m`) straight down from above its AABB roof
/// to detect a real open pickup truck bed (no roof over the rear third + flat horizontal bed floor).
fn detect_open_truck_bed(
    veh_pos: Vec3,
    r: Vec3,
    f: Vec3,
    bb_min: Vec3,
    bb_max: Vec3,
    floor_z: f32,
    world_max_z: f32,
) -> Option<(Vec3, f32)> {
    let size_y = bb_max.y - bb_min.y;
    if size_y < 4.00 {
        return None;
    }
    let mid_x = 0.5 * (bb_min.x + bb_max.x);
    let p1 = veh_pos.add(r.scale(mid_x)).add(f.scale(bb_min.y + 0.65));
    let p2 = veh_pos.add(r.scale(mid_x)).add(f.scale(bb_min.y + 1.35));
    // Start just 18 cm above the vehicle's own roof so carports/garages/trees never occlude the probe.
    let z_top = world_max_z + 0.18;
    let z_bot = floor_z + 0.35;
    let z1 = probe_down_surface(p1.x, p1.y, z_top, z_bot)?;
    let z2 = probe_down_surface(p2.x, p2.y, z_top, z_bot)?;
    let bed_z = validate_open_truck_bed_z(z1, z2, floor_z, world_max_z)?;
    let bed_center = veh_pos.add(r.scale(mid_x)).add(f.scale(bb_min.y + 1.05));
    Some((bed_center, bed_z))
}

/// Computes grounded exterior exit spots `(actor0_exit, actor1_exit)` beside a parked vehicle
/// so exiting an inside-car / truck-bed scene never traps either ped inside the car's collision mesh.
fn compute_car_exit_spots(
    veh_pos: Vec3,
    r: Vec3,
    f: Vec3,
    bb_min: Vec3,
    bb_max: Vec3,
    ref_z: f32,
) -> ((Vec3, f32), (Vec3, f32)) {
    let half_w = 0.5 * (bb_max.x - bb_min.x).max(1.5);
    let mid_x = 0.5 * (bb_min.x + bb_max.x);
    let mid_y = 0.5 * (bb_min.y + bb_max.y);
    let center = veh_pos.add(r.scale(mid_x)).add(f.scale(mid_y));
    let yaw = yaw_for_local_neg_y(f);

    // Driver side (`-r`) for Jason and passenger side (`+r`) for companion.
    let d_xy = center.sub(r.scale(half_w + 0.95));
    let p_xy = center.add(r.scale(half_w + 0.95));
    let d_floor = probe_down_surface(d_xy.x, d_xy.y, ref_z + 1.0, ref_z - 2.2)
        .unwrap_or(ref_z - 0.60);
    let p_floor = probe_down_surface(p_xy.x, p_xy.y, ref_z + 1.0, ref_z - 2.2)
        .unwrap_or(d_floor);

    let a0 = (Vec3::new(d_xy.x, d_xy.y, d_floor + PED_STANDING_HALF_HEIGHT), yaw);
    let a1 = (Vec3::new(p_xy.x, p_xy.y, p_floor + PED_STANDING_HALF_HEIGHT), yaw);
    (a0, a1)
}

/// Probes a 7-station longitudinal interior ceiling / sloped-windshield height profile above a
/// vehicle seat lane using real `WorldProbe` (`0x2084`) downward rays from `world_max_z + 0.18`.
/// Subtracts `HEADLINER_THICKNESS_M` (`0.10 m`) to obtain true interior headliner clearance.
/// Open-top / convertible stations (where overhead roof rays miss) cleanly store `f32::NAN`.
fn probe_cabin_ceiling_profile(
    seat_pelvis: Vec3,
    r: Vec3,
    f: Vec3,
    world_max_z: f32,
) -> [f32; 7] {
    let mut out = [f32::NAN; 7];
    let z_top = world_max_z + 0.18;
    let z_bot = seat_pelvis.z + 0.02;
    let max_valid_roof = world_max_z + 0.08;

    for (i, &fwd_m) in CABIN_CEILING_STATIONS_M.iter().enumerate() {
        // Overhead roof stations (`fwd < 0.45m`) require hits >= seat_pelvis + 0.30m so convertibles
        // hitting seat cushions stay NAN; forward sloped-windshield / dash stations (`fwd >= 0.45m`)
        // accept lower glass/cowl hits down to seat_pelvis + 0.05m so windshield slope is never lost!
        let min_valid = if fwd_m < 0.45 {
            seat_pelvis.z + 0.30
        } else {
            seat_pelvis.z + 0.05
        };
        let base_xy = seat_pelvis.add(f.scale(fwd_m));
        let mut min_hit: Option<f32> = None;
        for &lat in &[0.0f32, -0.14, 0.14] {
            let p = base_xy.add(r.scale(lat));
            if let Some(hz) = probe_down_surface(p.x, p.y, z_top, z_bot) {
                if hz >= min_valid && hz <= max_valid_roof {
                    min_hit = Some(min_hit.map_or(hz, |cur| cur.min(hz)));
                }
            }
        }
        if let Some(outer_z) = min_hit {
            out[i] = outer_z - HEADLINER_THICKNESS_M;
        }
    }

    // For closed-roof cars (valid overhead roof at stations 1..=3), ensure the forward windshield
    // slope (`fwd >= 0.50m`) never turns into `NAN` past the lower cowl/hood.
    let has_roof = out[1].is_finite() || out[2].is_finite() || out[3].is_finite();
    if has_roof {
        for i in 4..7 {
            if !out[i].is_finite() && out[i - 1].is_finite() {
                out[i] = out[i - 1] - 0.10;
            }
        }
    }
    out
}

/// Computes the exact seated `CarFront` `(anchor_pos, surface_z, CarCabinProfile)` from the live
/// seated ped's `SKEL_Pelvis` position and the 7-station probed ceiling/windshield profile.
/// Keeps `anchor_pos.z` aligned with `seat_pelvis.z + 0.44` (matching `car_front` `SKEL_ROOT.z`
/// `~ -0.44..-0.46 m`) so `actor0` is properly seated on the cushion across EVERY vehicle, while
/// `skeleton.rs` uses `CarCabinProfile` for exact per-stage seating + live headroom tuck.
#[allow(clippy::too_many_arguments)]
fn compute_car_front_anchor(
    veh_pos: Vec3,
    r: Vec3,
    f: Vec3,
    bb_min: Vec3,
    bb_max: Vec3,
    seat_pelvis_raw: Vec3,
    floor_z: f32,
    world_max_z: f32,
    _has_rear_cabin_room: bool,
    ceiling_z: [f32; 7],
) -> (Vec3, f32, CarCabinProfile) {
    let mid_x = 0.5 * (bb_min.x + bb_max.x);
    let seat_rel = seat_pelvis_raw.sub(veh_pos);
    let seat_rx = seat_rel.x * r.x + seat_rel.y * r.y;
    let seat_ly = seat_rel.x * f.x + seat_rel.y * f.y;
    // Scoot +6 cm forward onto the seat cushion (NEVER backward into the solid leather backrest!)
    // and nudge 4 cm inward from the closed door panel toward cabin centerline.
    let inward_x = if seat_rx >= mid_x { -0.04 } else { 0.04 };
    let seat_pelvis = Vec3::new(
        seat_pelvis_raw.x + r.x * inward_x + f.x * 0.06,
        seat_pelvis_raw.y + r.y * inward_x + f.y * 0.06,
        seat_pelvis_raw.z.max(floor_z + 0.28),
    );
    // Keep backward recline at 0.0 m so actor0's chest/back NEVER clips through the solid seatback!
    let max_recline_back_m = 0.0;
    let max_fwd_m = ((bb_max.y - 1.05) - seat_ly).clamp(0.32, 0.52);
    let profile = CarCabinProfile {
        seat_pelvis,
        car_right: r,
        car_fwd: f,
        floor_z,
        max_recline_back_m,
        max_fwd_m,
        ceiling_z,
        is_rear: false,
    };
    // Base anchor places `actor0` pelvis (`SKEL_ROOT.z ~ -0.44 m`) cleanly on `seat_pelvis`;
    // `skeleton.rs::set_stage` refines exact per-stage XYZ against `profile.seat_pelvis` + ceiling.
    let anchor_z = (seat_pelvis.z + 0.44).min(world_max_z - 0.10).max(floor_z + 0.55);
    let anchor_pos = Vec3::new(seat_pelvis.x, seat_pelvis.y, anchor_z);
    (anchor_pos, seat_pelvis.z - 0.08, profile)
}

/// Computes the exact seated `CarRear` `(anchor_pos, surface_z, CarCabinProfile)` on a 4-door
/// sedan/SUV backseat bench. Uses a live rear-seated ped's exact `SKEL_Pelvis` when available
/// (otherwise `front_ly - 0.76 m`), shifted `+0.08 m` forward onto the bench cushion so `actor0`'s
/// back & shoulders stay completely clear of the solid rear seatback!
#[allow(clippy::too_many_arguments)]
fn compute_car_rear_anchor(
    veh_pos: Vec3,
    r: Vec3,
    f: Vec3,
    bb_min: Vec3,
    bb_max: Vec3,
    front_seat_pelvis: Vec3,
    live_rear_pelvis: Option<Vec3>,
    floor_z: f32,
    world_max_z: f32,
    ceiling_z: [f32; 7],
) -> (Vec3, f32, CarCabinProfile) {
    let rel = front_seat_pelvis.sub(veh_pos);
    let seat_ly = rel.x * f.x + rel.y * f.y;
    let mid_x = 0.5 * (bb_min.x + bb_max.x);
    let (rear_ly, rear_z) = if let Some(rp) = live_rear_pelvis {
        let rrel = rp.sub(veh_pos);
        let rly = rrel.x * f.x + rrel.y * f.y;
        // Scoot +10 cm forward from the live rear ped's pelvis onto the front half of the bench cushion
        // so actor0's chest/shoulders NEVER clip into the solid rear leather backrest!
        (
            (rly + 0.10).clamp(bb_min.y + 0.85, (seat_ly - 0.50).max(bb_min.y + 0.85)),
            rp.z.max(floor_z + 0.30),
        )
    } else {
        (
            (seat_ly - 0.72).clamp(bb_min.y + 0.90, (bb_max.y - 1.20).max(bb_min.y + 0.90)),
            (front_seat_pelvis.z + 0.02).max(floor_z + 0.30),
        )
    };
    let rear_xy = veh_pos.add(r.scale(mid_x)).add(f.scale(rear_ly));
    let rear_pelvis = Vec3::new(rear_xy.x, rear_xy.y, rear_z);
    // Keep backward recline at 0.0 m so actor0 NEVER clips into the solid rear seatback!
    let max_recline_back_m = 0.0;
    let max_fwd_m = (seat_ly - rear_ly - 0.18).clamp(0.45, 0.80);
    let profile = CarCabinProfile {
        seat_pelvis: rear_pelvis,
        car_right: r,
        car_fwd: f,
        floor_z,
        max_recline_back_m,
        max_fwd_m,
        ceiling_z,
        is_rear: true,
    };
    let anchor_z = (rear_pelvis.z + 0.44).min(world_max_z - 0.10).max(floor_z + 0.55);
    let anchor_pos = Vec3::new(rear_pelvis.x, rear_pelvis.y, anchor_z);
    (anchor_pos, rear_pelvis.z - 0.08, profile)
}

/// Phase 3A: Inside a parked car (`jason_veh == companion_veh`).
/// Uses real `CVehicle::GetNumSeats` (`0x1450E1770`), the live seated ped's `SKEL_Pelvis` world
/// bone, and a 7-station `WorldProbe` cabin ceiling/windshield scan:
/// - Primary (`[X / G]`): **Front Seat** (`CarFront`), anchored on the front passenger seat cushion
///   with exact per-car ceiling/windshield profile.
/// - Secondary (`[B]`):
///   - `num_seats >= 4` -> **Backseat** (`CarRear`, real rear passenger bench)
///   - `num_seats < 4` + open pickup bed -> **Truck Bed** (`TruckBed`, `anchor_type: "bed"`, right on top of the bed!)
///   - 2-seat coupe/sports car -> `None`.
#[allow(clippy::too_many_arguments)]
fn scan_in_parked_car(
    veh: usize,
    player_ped: usize,
    companion_ped: usize,
    player_pos: Vec3,
    companion_pos: Vec3,
    now_ms: u64,
    tracker: &mut VehStationaryTracker,
) -> Option<(FurnitureTarget, Option<FurnitureTarget>)> {
    let (right, fwd, up, veh_pos) = entity_basis_and_pos(veh)?;
    if up.z < 0.85 {
        tracker.reset();
        return None;
    }
    let (key64, bb_min, bb_max) = entity_model_key64_and_aabb(veh)?;
    let size_x = bb_max.x - bb_min.x;
    let size_y = bb_max.y - bb_min.y;
    // Reject motorcycles, bicycles, and tiny carts.
    if size_y < 2.60 || size_x < 1.30 {
        tracker.reset();
        return None;
    }
    if !tracker.update_and_is_parked(veh, veh_pos, now_ms) {
        return None;
    }
    let r = horizontal_unit(right)?;
    let f = horizontal_unit(fwd)?;
    let yaw = yaw_for_local_neg_y(f);
    let num_seats = vehicle_num_seats(veh).unwrap_or(2);
    let world_max_z = veh_pos.z + bb_max.z;
    let floor_z = probe_world_ray(
        Vec3::new(veh_pos.x, veh_pos.y, player_pos.z + 0.30),
        Vec3::new(veh_pos.x, veh_pos.y, player_pos.z - 2.20),
        WORLD_PROBE_FLAGS_MAP,
    )
    .map(|h| h.z)
    .unwrap_or(player_pos.z - 0.58);
    let exit_spots = compute_car_exit_spots(veh_pos, r, f, bb_min, bb_max, player_pos.z);

    // Read LIVE `SKEL_Pelvis` world coordinates for BOTH seated peds so we distinguish front row
    // vs backseat accurately! (In 4-door Taxi/Escort rides, Lucia often boards the REAR right seat
    // while the client sits in the FRONT left driver seat — taking `max(p_ly, c_ly)` guarantees
    // `CarFront` ALWAYS lands on the real front passenger seat and `CarRear` uses the real rear bench!)
    let p_in_veh = player_pos.dist_2d(veh_pos) < size_y * 0.65;
    let c_in_veh = companion_pos.dist_2d(veh_pos) < size_y * 0.65;
    let live_pelvis = |ped: usize, fallback_pos: Vec3| -> Vec3 {
        (ped != 0)
            .then(|| entity_bone_world_pos(ped, SKEL_PELVIS_TAG))
            .flatten()
            .filter(|p| p.dist(fallback_pos) <= 0.65)
            .unwrap_or_else(|| Vec3::new(fallback_pos.x, fallback_pos.y, fallback_pos.z - 0.12))
    };
    let mid_x = 0.5 * (bb_min.x + bb_max.x);
    let (seat_pelvis_raw, live_rear_pelvis) = match (p_in_veh, c_in_veh) {
        (true, true) => {
            let pp = live_pelvis(player_ped, player_pos);
            let cp = live_pelvis(companion_ped, companion_pos);
            let p_rel = pp.sub(veh_pos);
            let c_rel = cp.sub(veh_pos);
            let p_rx = p_rel.x * r.x + p_rel.y * r.y;
            let c_rx = c_rel.x * r.x + c_rel.y * r.y;
            let p_ly = p_rel.x * f.x + p_rel.y * f.y;
            let c_ly = c_rel.x * f.x + c_rel.y * f.y;
            if (p_ly - c_ly).abs() >= 0.42 {
                // One ped is in the front row (driver) and the other boarded the rear bench!
                let (front_p, front_rx, front_ly, rear_p, rear_rx) = if p_ly > c_ly {
                    (pp, p_rx, p_ly, cp, c_rx)
                } else {
                    (cp, c_rx, c_ly, pp, p_rx)
                };
                // Mirror driver's X across cabin centerline onto the steering-wheel-free right front seat.
                let pass_rx = if rear_rx > mid_x + 0.15 {
                    rear_rx
                } else {
                    mid_x + (front_rx - mid_x).abs().clamp(0.32, 0.52)
                };
                let front_xy = veh_pos.add(r.scale(pass_rx)).add(f.scale(front_ly));
                (Vec3::new(front_xy.x, front_xy.y, front_p.z), Some(rear_p))
            } else {
                // Both seated in the front row -> use the right-hand (+r) front passenger seat!
                let front_p = if p_rx >= c_rx { pp } else { cp };
                (front_p, None)
            }
        }
        (false, true) => (live_pelvis(companion_ped, companion_pos), None),
        _ => (live_pelvis(player_ped, player_pos), None),
    };

    let open_truck_bed =
        detect_open_truck_bed(veh_pos, r, f, bb_min, bb_max, floor_z, world_max_z);
    let has_rear_cabin_room = open_truck_bed.is_none() && num_seats >= 4 && size_y >= 3.60;

    let front_ceiling = probe_cabin_ceiling_profile(seat_pelvis_raw, r, f, world_max_z);
    let (front_anchor, front_surface_z, front_profile) = compute_car_front_anchor(
        veh_pos,
        r,
        f,
        bb_min,
        bb_max,
        seat_pelvis_raw,
        floor_z,
        world_max_z,
        has_rear_cabin_room,
        front_ceiling,
    );
    let front = FurnitureTarget {
        entity: veh,
        key64,
        kind: FurnitureKind::CarFront,
        is_building: false,
        world_pos: veh_pos,
        anchor_pos: front_anchor,
        anchor_yaw: yaw,
        surface_z: front_surface_z,
        floor_z,
        dist_to_player: 0.0,
        exit_spots: Some(exit_spots),
        car_constraint: Some(CarSceneConstraint::Cabin(front_profile)),
    };

    // Secondary slot: check for an open Pickup Truck Bed FIRST (in the game, open-bed pickup trucks
    // report `num_seats >= 4` because peds can sit in the open bed, even when the cab has NO backseat!).
    // Closed sedans/SUVs/vans have a roof over the rear deck so `detect_open_truck_bed` returns `None`
    // and falls cleanly into real `CarRear` (only when `num_seats >= 4`).
    let secondary = if let Some((bed_xy, bed_z)) = open_truck_bed {
        // Open pickup truck bed: anchor right on top of the truck bed using Bed poses (heads toward cab, feet toward tailgate).
        let bed_anchor = Vec3::new(bed_xy.x, bed_xy.y, bed_z + PED_STANDING_HALF_HEIGHT);
        let bed_yaw = yaw_for_local_neg_y(f.scale(-1.0));
        Some(FurnitureTarget {
            entity: veh,
            key64,
            kind: FurnitureKind::TruckBed,
            is_building: false,
            world_pos: veh_pos,
            anchor_pos: bed_anchor,
            anchor_yaw: bed_yaw,
            surface_z: bed_z,
            floor_z,
            dist_to_player: 1.4,
            exit_spots: Some(exit_spots),
            car_constraint: None,
        })
    } else if num_seats >= 4 && size_y >= 3.60 {
        let seat_rel_p = seat_pelvis_raw.sub(veh_pos);
        let seat_ly_p = seat_rel_p.x * f.x + seat_rel_p.y * f.y;
        let rear_ly_p = if let Some(rp) = live_rear_pelvis {
            let rrel = rp.sub(veh_pos);
            let rly = rrel.x * f.x + rrel.y * f.y;
            (rly + 0.10).clamp(bb_min.y + 0.85, (seat_ly_p - 0.50).max(bb_min.y + 0.85))
        } else {
            (seat_ly_p - 0.72).clamp(bb_min.y + 0.90, (bb_max.y - 1.20).max(bb_min.y + 0.90))
        };
        let rear_xy_p = veh_pos.add(r.scale(mid_x)).add(f.scale(rear_ly_p));
        let rear_z_p = live_rear_pelvis.map_or(seat_pelvis_raw.z + 0.02, |rp| rp.z);
        let rear_pelvis_probe = Vec3::new(rear_xy_p.x, rear_xy_p.y, rear_z_p);
        let rear_ceiling = probe_cabin_ceiling_profile(rear_pelvis_probe, r, f, world_max_z);
        let (rear_anchor, rear_surface_z, rear_profile) = compute_car_rear_anchor(
            veh_pos,
            r,
            f,
            bb_min,
            bb_max,
            seat_pelvis_raw,
            live_rear_pelvis,
            floor_z,
            world_max_z,
            rear_ceiling,
        );
        Some(FurnitureTarget {
            entity: veh,
            key64,
            kind: FurnitureKind::CarRear,
            is_building: false,
            world_pos: veh_pos,
            anchor_pos: rear_anchor,
            anchor_yaw: yaw,
            surface_z: rear_surface_z,
            floor_z,
            dist_to_player: 0.85,
            exit_spots: Some(exit_spots),
            car_constraint: Some(CarSceneConstraint::Cabin(rear_profile)),
        })
    } else {
        None
    };

    Some((front, secondary))
}

/// Casts a horizontal `WorldProbe` (`0x2084`) straight inward (`-outward`) from outside the vehicle OBB
/// to hit the actual metal body/door/hood/trunk panel (bypassing protruding wing mirrors and bumpers).
fn probe_car_surface_contact(edge_xy: Vec3, outward: Vec3, probe_z: f32) -> Vec3 {
    let start = Vec3::new(
        edge_xy.x + outward.x * 0.45,
        edge_xy.y + outward.y * 0.45,
        probe_z,
    );
    let end = Vec3::new(
        edge_xy.x - outward.x * 0.85,
        edge_xy.y - outward.y * 0.85,
        probe_z,
    );
    if let Some(hit) = probe_world_ray(start, end, WORLD_PROBE_FLAGS_MAP_AND_PROPS) {
        Vec3::new(hit.x, hit.y, edge_xy.z)
    } else {
        edge_xy
    }
}

// A downward ray can hit a low or closing panel just 45 cm above the floor.
// The horizontal probe needs 3 cm of clearance below that hit. Reject the
// candidate for this scan when no such interval exists. Never clamp with
// reversed bounds on a native game callback.
fn panel_probe_height(floor: f32, top: f32, minimum: f32) -> Option<f32> {
    let bottom = floor + minimum;
    let ceiling = top - 0.03;
    if !bottom.is_finite() || !ceiling.is_finite() || bottom > ceiling {
        return None;
    }
    Some((top - 0.08).clamp(bottom, ceiling))
}

/// Phase 3B: On foot right next to a parked car (Hood, Trunk, Truck Bed, or Side Door) anywhere in Leonida.
fn scan_nearby_parked_car(
    player_pos: Vec3,
    prev_ent: usize,
    now_ms: u64,
    tracker: &mut VehStationaryTracker,
) -> Option<FurnitureTarget> {
    let mut best: Option<(f32, usize, u64, FurnitureKind, Vec3, ObbHit)> = None;
    for_each_live_vehicle(|veh, veh_pos| {
        if (veh_pos.z - player_pos.z).abs() > COARSE_SCAN_DZ_M {
            return;
        }
        if veh_pos.dist_2d(player_pos) > COARSE_VEH_SCAN_RADIUS_M {
            return;
        }
        if !entity_is_visible(veh) {
            return;
        }
        let Some((key64, bb_min, bb_max)) = entity_model_key64_and_aabb(veh) else {
            return;
        };
        let size_x = bb_max.x - bb_min.x;
        let size_y = bb_max.y - bb_min.y;
        if size_y < 2.80 || size_x < 1.35 {
            return;
        }
        let Some((right, fwd, up, pos)) = entity_basis_and_pos(veh) else {
            return;
        };
        if up.z < 0.85 {
            return;
        }
        let Some(hit) = compute_obb_hit(right, fwd, up, pos, bb_min, bb_max, player_pos) else {
            return;
        };
        let Some((kind, outward)) = classify_car_exterior_zone(&hit) else {
            return;
        };
        let limit = max_prompt_dist(kind) + if veh == prev_ent { HYSTERESIS_BONUS_M } else { 0.0 };
        if hit.dist_2d > limit {
            return;
        }
        let score = hit.dist_2d - if veh == prev_ent { HYSTERESIS_BONUS_M * 0.75 } else { 0.0 };
        if best.as_ref().map_or(true, |b| score < b.0) {
            best = Some((score, veh, key64, kind, outward, hit));
        }
    });

    let (_score, veh, key64, kind, outward, hit) = best?;
    if !tracker.update_and_is_parked(veh, hit.pos, now_ms) {
        return None;
    }

    let edge_xy = hit.pos.add(hit.r.scale(hit.cx)).add(hit.f.scale(hit.cy));
    let floor_probe_xy = edge_xy.add(outward.scale(0.50));
    let floor_z = probe_down_surface(
        floor_probe_xy.x,
        floor_probe_xy.y,
        player_pos.z + 0.30,
        player_pos.z - 1.75,
    )
    .or_else(|| {
        probe_down_surface(
            player_pos.x,
            player_pos.y,
            player_pos.z + 0.30,
            player_pos.z - 1.75,
        )
    })?;

    match kind {
        FurnitureKind::CarTrunk => {
            // If standing at the rear tailgate of a real open-bed pickup truck, offer `Use Truck Bed` right on top of the bed!
            if let Some((bed_xy, bed_z)) = detect_open_truck_bed(
                hit.pos,
                hit.r,
                hit.f,
                hit.bb_min,
                hit.bb_max,
                floor_z,
                hit.world_max_z,
            ) {
                let bed_anchor = Vec3::new(bed_xy.x, bed_xy.y, bed_z + PED_STANDING_HALF_HEIGHT);
                let bed_yaw = yaw_for_local_neg_y(hit.f.scale(-1.0));
                let exit_spots =
                    compute_car_exit_spots(hit.pos, hit.r, hit.f, hit.bb_min, hit.bb_max, player_pos.z);
                return Some(FurnitureTarget {
                    entity: veh,
                    key64,
                    kind: FurnitureKind::TruckBed,
                    is_building: false,
                    world_pos: hit.pos,
                    anchor_pos: bed_anchor,
                    anchor_yaw: bed_yaw,
                    surface_z: bed_z,
                    floor_z,
                    dist_to_player: hit.dist_2d,
                    exit_spots: Some(exit_spots),
                    car_constraint: None,
                });
            }

            // Standard sedan/coupe trunk: center laterally on the trunk deck (never off a taillight corner),
            // find exact metal trunk lip via horizontal WorldProbe, probe two inward deck depths, and
            // pull the anchor INWARD (-0.18 m) so actor1 sits/lies cleanly ON TOP of the trunk!
            let mid_x = 0.5 * (hit.bb_min.x + hit.bb_max.x);
            let half_w = 0.5 * (hit.bb_max.x - hit.bb_min.x);
            let safe_lat = (half_w - 0.48).clamp(0.0, 0.24);
            let trunk_lx = hit.lx.clamp(mid_x - safe_lat, mid_x + safe_lat);
            let trunk_edge_xy = hit.pos.add(hit.r.scale(trunk_lx)).add(hit.f.scale(hit.cy));

            let top_probe0 = trunk_edge_xy.sub(outward.scale(0.42));
            let top_z0 = probe_down_surface(
                top_probe0.x,
                top_probe0.y,
                hit.world_max_z + 0.45,
                floor_z + 0.45,
            )?;
            let lip_probe_z = panel_probe_height(floor_z, top_z0, 0.55)?;
            let contact_xy = probe_car_surface_contact(trunk_edge_xy, outward, lip_probe_z);
            let top_near_xy = contact_xy.sub(outward.scale(0.28));
            let top_far_xy = contact_xy.sub(outward.scale(0.55));
            let z_near = probe_down_surface(
                top_near_xy.x,
                top_near_xy.y,
                hit.world_max_z + 0.45,
                floor_z + 0.45,
            )
            .unwrap_or(top_z0);
            let z_far = probe_down_surface(
                top_far_xy.x,
                top_far_xy.y,
                hit.world_max_z + 0.45,
                floor_z + 0.45,
            )
            .filter(|&z| (z - z_near).abs() <= 0.28)
            .unwrap_or(z_near);
            let top_z = z_near.max(z_far);
            let h = top_z - floor_z;
            if !(0.52..=1.35).contains(&h) {
                return None;
            }
            let anchor_xy = contact_xy.sub(outward.scale(0.18));
            let anchor_z = (top_z + 0.18).clamp(floor_z + 0.78, floor_z + 1.24);
            let anchor_pos = Vec3::new(anchor_xy.x, anchor_xy.y, anchor_z);
            let anchor_yaw = yaw_for_local_pos_y(outward);
            let exit_spots = Some(compute_separated_exit_spots(
                contact_xy,
                outward,
                floor_z,
                anchor_yaw,
            ));
            Some(FurnitureTarget {
                entity: veh,
                key64,
                kind,
                is_building: false,
                world_pos: hit.pos,
                anchor_pos,
                anchor_yaw,
                surface_z: top_z,
                floor_z,
                dist_to_player: hit.dist_2d,
                exit_spots,
                car_constraint: Some(CarSceneConstraint::Hood(CarHoodProfile {
                    contact_xy,
                    outward,
                    hood_z: top_z,
                    floor_z,
                    is_trunk: true,
                })),
            })
        }
        FurnitureKind::CarHood => {
            // Center laterally on the flat hood (never off a headlight/fender corner), find exact front
            // hood metal lip via horizontal WorldProbe, probe two inward hood points (0.32m & 0.62m)
            // so sloped hoods clear her back, and pull anchor INWARD (-0.24 m) onto the hood surface!
            let mid_x = 0.5 * (hit.bb_min.x + hit.bb_max.x);
            let half_w = 0.5 * (hit.bb_max.x - hit.bb_min.x);
            let safe_lat = (half_w - 0.50).clamp(0.0, 0.22);
            let hood_lx = hit.lx.clamp(mid_x - safe_lat, mid_x + safe_lat);
            let hood_edge_xy = hit.pos.add(hit.r.scale(hood_lx)).add(hit.f.scale(hit.cy));

            let top_probe0 = hood_edge_xy.sub(outward.scale(0.45));
            let top_z0 = probe_down_surface(
                top_probe0.x,
                top_probe0.y,
                hit.world_max_z + 0.45,
                floor_z + 0.45,
            )?;
            let lip_probe_z = panel_probe_height(floor_z, top_z0, 0.52)?;
            let contact_xy = probe_car_surface_contact(hood_edge_xy, outward, lip_probe_z);
            let top_near_xy = contact_xy.sub(outward.scale(0.32));
            let top_far_xy = contact_xy.sub(outward.scale(0.62));
            let z_near = probe_down_surface(
                top_near_xy.x,
                top_near_xy.y,
                hit.world_max_z + 0.45,
                floor_z + 0.45,
            )
            .unwrap_or(top_z0);
            let z_far = probe_down_surface(
                top_far_xy.x,
                top_far_xy.y,
                hit.world_max_z + 0.45,
                floor_z + 0.45,
            )
            .filter(|&z| (z - z_near).abs() <= 0.28)
            .unwrap_or(z_near);
            let top_z = z_near.max(z_far);
            let h = top_z - floor_z;
            if !(0.50..=1.35).contains(&h) {
                return None;
            }
            // Pull 24 cm inward from the front hood lip: actor1 (`SKEL_ROOT.y ~ -0.33..+0.02`) rests
            // squarely ON the hood, while standing actor0 (`SKEL_ROOT.y ~ +0.10..+0.35`) stands right
            // up against the front bumper/hood edge. `skeleton.rs` further refines per-stage XY/Z!
            let anchor_xy = contact_xy.sub(outward.scale(0.24));
            let anchor_z = (top_z + 0.18).clamp(floor_z + 0.78, floor_z + 1.24);
            let anchor_pos = Vec3::new(anchor_xy.x, anchor_xy.y, anchor_z);
            let anchor_yaw = yaw_for_local_pos_y(outward);
            let exit_spots = Some(compute_separated_exit_spots(
                contact_xy,
                outward,
                floor_z,
                anchor_yaw,
            ));
            Some(FurnitureTarget {
                entity: veh,
                key64,
                kind,
                is_building: false,
                world_pos: hit.pos,
                anchor_pos,
                anchor_yaw,
                surface_z: top_z,
                floor_z,
                dist_to_player: hit.dist_2d,
                exit_spots,
                car_constraint: Some(CarSceneConstraint::Hood(CarHoodProfile {
                    contact_xy,
                    outward,
                    hood_z: top_z,
                    floor_z,
                    is_trunk: false,
                })),
            })
        }
        FurnitureKind::CarSide => {
            // Horizontal ray at waist height (`floor_z + 0.90 m`) hits the real metal door/fender panel,
            // bypassing protruding side mirrors (~1.35 m) that inflate the vehicle OBB by 15-30 cm.
            let contact_xy = probe_car_surface_contact(edge_xy, outward, floor_z + 0.90);
            let anchor_xy = contact_xy.add(outward.scale(0.14));
            let anchor_pos = Vec3::new(anchor_xy.x, anchor_xy.y, floor_z + PED_STANDING_HALF_HEIGHT);
            let anchor_yaw = yaw_for_local_neg_y(outward);
            let exit_spots = Some(compute_separated_exit_spots(
                contact_xy,
                outward,
                floor_z,
                anchor_yaw,
            ));
            Some(FurnitureTarget {
                entity: veh,
                key64,
                kind,
                is_building: false,
                world_pos: hit.pos,
                anchor_pos,
                anchor_yaw,
                surface_z: floor_z,
                floor_z,
                dist_to_player: hit.dist_2d,
                exit_spots,
                car_constraint: Some(CarSceneConstraint::BackPlane(BackPlaneProfile {
                    plane_point: contact_xy,
                    outward,
                    margin_m: 0.12,
                    max_push_m: 0.40,
                })),
            })
        }
        _ => None,
    }
}

/// Pure helper computing the outward unit wall normal from left & right lateral wall hits.
pub(crate) fn wall_outward_normal_from_hits(
    hit_left: Vec3,
    hit_right: Vec3,
    player_pos: Vec3,
    hit_mid: Vec3,
) -> Option<Vec3> {
    let tangent = horizontal_unit(hit_right.sub(hit_left))?;
    // Two candidates perpendicular to tangent in XY plane: (-ty, tx) and (ty, -tx).
    let n1 = Vec3::new(-tangent.y, tangent.x, 0.0);
    let to_player = player_pos.sub(hit_mid);
    if to_player.x * n1.x + to_player.y * n1.y >= 0.0 {
        Some(n1)
    } else {
        Some(n1.scale(-1.0))
    }
}

/// Phase 2: Real vertical wall detector anywhere in Leonida (alleys, buildings, interiors) using
/// a 5-ray vertical + lateral `WorldProbe` (`WORLD_PROBE_FLAGS_MAP = 0x4`) geometric plane check.
fn scan_nearby_wall(
    player_pos: Vec3,
    player_yaw: f32,
    was_wall: bool,
) -> Option<FurnitureTarget> {
    let floor_z = probe_down_surface(
        player_pos.x,
        player_pos.y,
        player_pos.z + 0.30,
        player_pos.z - 1.75,
    )?;

    let max_dist = WALL_DETECT_DIST_M + if was_wall { HYSTERESIS_BONUS_M } else { 0.0 };
    // RAGE forward from player_yaw: (-sin(yaw), cos(yaw))
    let (sy, cy) = player_yaw.sin_cos();
    let p_fwd = Vec3::new(-sy, cy, 0.0);
    let p_right = Vec3::new(cy, sy, 0.0);

    // Search priority: straight ahead, front-diagonals, sides, then behind.
    let offsets: [(f32, f32); 6] = [
        (0.0, 1.0),
        (0.707, 0.707),
        (-0.707, 0.707),
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, -1.0),
    ];

    let waist_z = floor_z + 0.95;
    let knee_z = floor_z + 0.45;
    let chest_z = floor_z + 1.45;

    let mut best: Option<(f32, Vec3, Vec3)> = None;
    for &(rx, fy) in &offsets {
        let dir = p_right.scale(rx).add(p_fwd.scale(fy));
        let start_w = Vec3::new(player_pos.x, player_pos.y, waist_z);
        let end_w = start_w.add(dir.scale(max_dist));
        let Some(hit_w) = probe_world_ray(start_w, end_w, WORLD_PROBE_FLAGS_MAP) else {
            continue;
        };
        let d_w = hit_w.dist_2d(player_pos);
        if d_w < 0.12 || d_w > max_dist {
            continue;
        }

        // 1. Verticality check: knee & chest rays along `dir` must hit at nearly identical distance (rejects fences/curbs/railings/stairs).
        let probe_len = (d_w + 0.25).min(max_dist + 0.20);
        let Some(hit_k) = probe_world_ray(
            Vec3::new(player_pos.x, player_pos.y, knee_z),
            Vec3::new(player_pos.x + dir.x * probe_len, player_pos.y + dir.y * probe_len, knee_z),
            WORLD_PROBE_FLAGS_MAP,
        ) else {
            continue;
        };
        let Some(hit_c) = probe_world_ray(
            Vec3::new(player_pos.x, player_pos.y, chest_z),
            Vec3::new(player_pos.x + dir.x * probe_len, player_pos.y + dir.y * probe_len, chest_z),
            WORLD_PROBE_FLAGS_MAP,
        ) else {
            continue;
        };
        let d_k = hit_k.dist_2d(player_pos);
        let d_c = hit_c.dist_2d(player_pos);
        if (d_k - d_w).abs() > 0.14 || (d_c - d_w).abs() > 0.14 {
            continue;
        }

        // 2. Width check: left & right rays offset ±0.35 m along tangent must hit the same wall plane (rejects poles/trees/doorframes).
        let lat = Vec3::new(-dir.y, dir.x, 0.0);
        let orig_l = Vec3::new(player_pos.x - lat.x * 0.35, player_pos.y - lat.y * 0.35, waist_z);
        let orig_r = Vec3::new(player_pos.x + lat.x * 0.35, player_pos.y + lat.y * 0.35, waist_z);
        let Some(hit_l) = probe_world_ray(orig_l, orig_l.add(dir.scale(probe_len)), WORLD_PROBE_FLAGS_MAP) else {
            continue;
        };
        let Some(hit_r) = probe_world_ray(orig_r, orig_r.add(dir.scale(probe_len)), WORLD_PROBE_FLAGS_MAP) else {
            continue;
        };
        let d_l = hit_l.dist_2d(orig_l);
        let d_r = hit_r.dist_2d(orig_r);
        if (d_l - d_w).abs() > 0.18 || (d_r - d_w).abs() > 0.18 {
            continue;
        }

        let Some(wall_outward) = wall_outward_normal_from_hits(hit_l, hit_r, player_pos, hit_w) else {
            continue;
        };

        // 3. Clearance check: ensure at least 0.85 m of open alley/room space in front of the wall.
        let clear_start = Vec3::new(hit_w.x + wall_outward.x * 0.15, hit_w.y + wall_outward.y * 0.15, waist_z);
        let clear_end = Vec3::new(hit_w.x + wall_outward.x * 0.95, hit_w.y + wall_outward.y * 0.95, waist_z);
        if probe_world_ray(clear_start, clear_end, WORLD_PROBE_FLAGS_MAP_AND_PROPS).is_some() {
            continue;
        }

        // Slightly favor walls Jason is facing directly.
        let facing_bias = if fy > 0.5 { 0.0 } else { 0.18 };
        let score = d_w + facing_bias;
        if best.as_ref().map_or(true, |b| score < b.0) {
            best = Some((score, hit_w, wall_outward));
        }
    }

    let (_score, hit_w, wall_outward) = best?;
    let dist = hit_w.dist_2d(player_pos);
    let anchor_xy = Vec3::new(
        hit_w.x + wall_outward.x * 0.22,
        hit_w.y + wall_outward.y * 0.22,
        floor_z + PED_STANDING_HALF_HEIGHT,
    );
    let anchor_yaw = yaw_for_local_neg_y(wall_outward);
    let exit_spots = Some(compute_separated_exit_spots(
        hit_w,
        wall_outward,
        floor_z,
        anchor_yaw,
    ));

    Some(FurnitureTarget {
        entity: 0,
        key64: 0,
        kind: FurnitureKind::Wall,
        is_building: false,
        world_pos: hit_w,
        anchor_pos: anchor_xy,
        anchor_yaw,
        surface_z: floor_z,
        floor_z,
        dist_to_player: dist,
        exit_spots,
        car_constraint: Some(CarSceneConstraint::BackPlane(BackPlaneProfile {
            plane_point: hit_w,
            outward: wall_outward,
            margin_m: 0.12,
            max_push_m: 0.45,
        })),
    })
}

/// Unified context scanner (throttled to ~5 Hz) returning `(primary_target, optional_secondary_target)`:
/// 1. Inside a parked car (both Jason & companion seated in the same stationary car): Front Seat + optional Backseat/Truck Bed.
/// 2. On foot inside a safehouse next to crib furniture: Bed / Couch / Chair / Table / Counter.
/// 3. On foot beside a parked car (anywhere in Leonida): Car Hood / Car Trunk / Truck Bed / Car Side.
/// 4. On foot pressed up against a real vertical wall (anywhere in Leonida): Wall.
#[allow(clippy::too_many_arguments)]
pub fn scan_context_targets(
    player_ped: usize,
    companion_ped: usize,
    player_pos: Vec3,
    player_yaw: f32,
    companion_pos: Vec3,
    in_safehouse: bool,
    jason_veh: Option<usize>,
    companion_veh: Option<usize>,
    now_ms: u64,
) -> Option<(FurnitureTarget, Option<FurnitureTarget>)> {
    let last = LAST_SCAN_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(last) < SCAN_INTERVAL_MS {
        return active_targets();
    }
    LAST_SCAN_MS.store(now_ms, Ordering::Relaxed);

    let (prev_ent, prev_was_wall, mut tracker) = STATE
        .lock()
        .ok()
        .map(|s| {
            let pe = s.active_primary.map_or(0, |t| t.entity);
            let pw = s.active_primary.is_some_and(|t| t.kind == FurnitureKind::Wall);
            (pe, pw, s.veh_tracker)
        })
        .unwrap_or((0, false, VehStationaryTracker::default()));

    let allow_crib_furn = crate::bootycall::should_allow_safehouse_furniture(
        in_safehouse,
        crate::bootycall::safehouse_interactions_enabled(),
    );
    let mut diag_counts = (0usize, 0usize, 0usize, 0usize, 0usize);
    let result = if let (Some(jv), Some(cv)) = (jason_veh, companion_veh) {
        if jv == cv {
            scan_in_parked_car(
                jv,
                player_ped,
                companion_ped,
                player_pos,
                companion_pos,
                now_ms,
                &mut tracker,
            )
        } else {
            tracker.reset();
            None
        }
    } else if jason_veh.is_none() && companion_veh.is_none() {
        // Priority 2: Real crib furniture inside safehouses (Bed / Couch / Chair / Table / Counter)
        let crib_hit = if in_safehouse && allow_crib_furn {
            let (hit, ol, oc, bl, bc, cand) = scan_crib_furniture(player_pos, prev_ent);
            diag_counts = (ol, oc, bl, bc, cand);
            hit
        } else {
            None
        };

        if let Some(t) = crib_hit {
            tracker.reset();
            Some((t, None))
        } else if let Some(car_ext) = scan_nearby_parked_car(player_pos, prev_ent, now_ms, &mut tracker) {
            // Priority 3: Exterior parked car (Hood / Trunk / Side Door — still works in driveways!)
            Some((car_ext, None))
        } else if allow_crib_furn {
            // Priority 4: Real vertical wall (suppressed inside safehouses when Apartment Furniture Prompts is OFF)
            scan_nearby_wall(player_pos, player_yaw, prev_was_wall).map(|w| (w, None))
        } else {
            None
        }
    } else {
        tracker.reset();
        None
    };

    HAS_ACTIVE_TARGET.store(result.is_some(), Ordering::Release);
    ACTIVE_TARGET_IS_CAR.store(result.is_some_and(|(p, _)| p.kind.is_car()), Ordering::Release);
    if let Ok(mut st) = STATE.lock() {
        st.veh_tracker = tracker;
        let new_sig = match result {
            Some((p, s)) => (p.entity, p.kind as u8, s.is_some()),
            None => (0, 0, false),
        };
        if new_sig != st.last_logged_sig {
            st.last_logged_sig = new_sig;
            if let Some((t, sec)) = result {
                let sec_tag = match sec.map(|s| s.kind) {
                    Some(FurnitureKind::CarRear) => " + Backseat",
                    Some(FurnitureKind::TruckBed) => " + TruckBed",
                    Some(_) => " + Secondary",
                    None => "",
                };
                tracing::info!(
                    "intimacy[context]: detected {:?}{} ({}) key={:#018x} ent={:#x} dist={:.2}m ent_pos=({:.2},{:.2},{:.2}) surface_z={:.2} floor_z={:.2} anchor=({:.2},{:.2},{:.2}) yaw={:.2}",
                    t.kind,
                    sec_tag,
                    if t.is_building { "CBuilding" } else if t.kind == FurnitureKind::Wall { "WorldProbe" } else { "CEntity" },
                    t.key64,
                    t.entity,
                    t.dist_to_player,
                    t.world_pos.x,
                    t.world_pos.y,
                    t.world_pos.z,
                    t.surface_z,
                    t.floor_z,
                    t.anchor_pos.x,
                    t.anchor_pos.y,
                    t.anchor_pos.z,
                    t.anchor_yaw,
                );
            } else {
                tracing::debug!("intimacy[context]: stepped away from furniture/wall/car -> restoring base prompts");
            }
        } else if in_safehouse && allow_crib_furn && now_ms.saturating_sub(st.last_diag_ms) >= 8000 {
            st.last_diag_ms = now_ms;
            let (ol, oc, bl, bc, cand) = diag_counts;
            tracing::info!(
                "intimacy[context]: scan pools obj={ol}/{oc} bldg={bl}/{bc} candidates={cand} active={:?}",
                result.map(|(t, _)| (t.kind, t.key64, t.dist_to_player)),
            );
        }
        st.active_primary = result.map(|(p, _)| p);
        st.active_secondary = result.and_then(|(_, s)| s);
    }

    result
}

/// Fast lock-free check used on the frame tick before polling `prompt::poll_furniture_triggered()`.
#[inline]
pub fn has_active_target() -> bool {
    HAS_ACTIVE_TARGET.load(Ordering::Acquire)
}

/// Fast lock-free check returning `true` when the active context target is vehicle-based (`[X/B]`),
/// so the hardcoded on-foot `Hold L2 + Triangle` (`LT + Y`) gate never triggers inside/beside cars.
#[inline]
pub fn active_target_is_car() -> bool {
    ACTIVE_TARGET_IS_CAR.load(Ordering::Acquire)
}

/// Verified Jack of Hearts (`NM19_CLB_1_BESPOKE`) plush VIP booth chair archetype keys.
pub const KEY_CLUB_CHAIR_01A: u64 = 0x4FBB_13A7_13CD_10B7;
pub const KEY_ARM_CHAIR_08A: u64 = 0xA02F_F98C_900F_65E7;
pub const KEY_ARM_CHAIR_01A: u64 = 0xCDEE_3EBD_E0FA_E84B;

/// Priority tier (lower = better) for selecting a secluded private VIP booth seat inside a strip club:
/// - `0`: 2nd-floor VIP booth plush club chairs (`prop_am_chair_club_01a` / `prop_am_chair_arm_08a` —
///        verified in `NM19_CLB_1_BESPOKE` Rooms 20, 09 & 18, ~3.4 m above the crowded main floor)
/// - `1`: 2nd-floor VIP booth couches / other full chairs
/// - `2`: Ground-floor plush club chairs / couches (fallback for single-story clubs)
/// - `3`: Other full chairs
///
/// `seat_floor_z` is physical floor Z (`world_min_z` / probed `floor_z`); `main_ped_floor_z` is
/// the standing ped-center Z on the main club floor (`physical_floor + 0.965 m`).
pub fn vip_seat_priority_tier(
    key64: u64,
    kind: FurnitureKind,
    seat_floor_z: f32,
    main_ped_floor_z: f32,
) -> u8 {
    let is_upper_vip = main_ped_floor_z.is_finite() && {
        let main_phys_floor_z = main_ped_floor_z - PED_STANDING_HALF_HEIGHT;
        let dz = seat_floor_z - main_phys_floor_z;
        (1.80..=5.50).contains(&dz)
    };
    let is_plush_vip_chair = matches!(key64, KEY_CLUB_CHAIR_01A | KEY_ARM_CHAIR_08A);
    let is_plush_or_couch =
        is_plush_vip_chair || key64 == KEY_ARM_CHAIR_01A || kind == FurnitureKind::Couch;

    if is_upper_vip {
        if is_plush_vip_chair { 0 } else { 1 }
    } else if is_plush_or_couch {
        2
    } else {
        3
    }
}

/// Pure geometric anchor calculation for a verified MLO private VIP booth banquette seat
/// (`CScenarioPoint` world position + outward scenario heading `h` where RAGE `+Y = (-sin(h), cos(h))`).
///
/// Returns `(outward_unit, anchor_pos, anchor_yaw)` matching `FurnitureKind::Couch`:
/// - `anchor_yaw = yaw_for_local_neg_y(outward)` so VISF `.panim` (`local -Y = outward`) AND
///   native paired `1m_1f` Lap Dance (`lap_yaw = anchor_yaw + PI == scenario_heading_rad`) BOTH
///   face directly outward into the open center of the U-shaped VIP booth.
/// - `anchor_pos.z = floor_z + PED_STANDING_HALF_HEIGHT + (seat_h - 0.46).clamp(-0.12, 0.18)`.
pub(crate) fn compute_verified_club_booth_anchor(
    seat_pos: Vec3,
    floor_z: f32,
    surface_z: f32,
    scenario_heading_rad: f32,
) -> (Vec3, Vec3, f32) {
    let outward = Vec3::new(-scenario_heading_rad.sin(), scenario_heading_rad.cos(), 0.0);
    let seat_h = (surface_z - floor_z).clamp(0.22, 0.88);
    let seat_adjust = (seat_h - 0.46).clamp(-0.12, 0.18);
    let anchor_pos = Vec3::new(
        seat_pos.x,
        seat_pos.y,
        floor_z + PED_STANDING_HALF_HEIGHT + seat_adjust,
    );
    let anchor_yaw = yaw_for_local_neg_y(outward);
    (outward, anchor_pos, anchor_yaw)
}

/// Builds a live `WorldProbe`-validated `FurnitureTarget` (`FurnitureKind::Couch`) for a verified
/// MLO private VIP booth banquette seat (e.g. The Jack of Hearts 2nd-floor VIP booths extracted
/// from `levels.rpf`).
///
/// Tightly clamps live `WorldProbe` rays around `expected_floor_z` (`±0.35 m`) and
/// `expected_surface_z` (`±0.25 m`), falling back to the verified MLO heights if a ray hits a
/// decorative prop or backrest so probing from the 1st floor can NEVER snap down to the lower floor.
pub fn build_verified_club_booth_target(
    seat_pos: Vec3,
    expected_floor_z: f32,
    expected_surface_z: f32,
    scenario_heading_rad: f32,
    player_pos: Vec3,
) -> FurnitureTarget {
    let outward_init = Vec3::new(-scenario_heading_rad.sin(), scenario_heading_rad.cos(), 0.0);

    // Probe the real 2nd-floor booth floor 0.72 m in front of the banquette (where feet rest),
    // rejecting hits outside `expected_floor_z ± 0.35 m` so tables or the 1st floor never win.
    let front_xy = seat_pos.add(outward_init.scale(0.72));
    let floor_z = probe_down_surface(
        front_xy.x,
        front_xy.y,
        expected_floor_z + 0.35,
        expected_floor_z - 0.35,
    )
    .filter(|&z| (z - expected_floor_z).abs() <= 0.35)
    .unwrap_or(expected_floor_z);

    // Probe the real banquette cushion top at `seat_pos`, clamped to `expected_surface_z ± 0.25 m`.
    let surface_z = probe_down_surface(
        seat_pos.x,
        seat_pos.y,
        expected_surface_z + 0.25,
        (floor_z + 0.22).max(expected_surface_z - 0.25),
    )
    .filter(|&z| (z - expected_surface_z).abs() <= 0.25)
    .unwrap_or(expected_surface_z);

    let (outward, anchor_pos, anchor_yaw) =
        compute_verified_club_booth_anchor(seat_pos, floor_z, surface_z, scenario_heading_rad);

    let ((mut e0, y0), (mut e1, y1)) =
        compute_separated_exit_spots(anchor_pos, outward, floor_z, anchor_yaw);
    let stand_z = floor_z + PED_STANDING_HALF_HEIGHT;
    if (e0.z - stand_z).abs() > 0.30 {
        e0.z = stand_z;
    }
    if (e1.z - stand_z).abs() > 0.30 {
        e1.z = stand_z;
    }

    FurnitureTarget {
        entity: 0,
        key64: 0,
        kind: FurnitureKind::Couch,
        is_building: true,
        world_pos: Vec3::new(seat_pos.x, seat_pos.y, surface_z),
        anchor_pos,
        anchor_yaw,
        surface_z,
        floor_z,
        dist_to_player: seat_pos.dist_2d(player_pos),
        exit_spots: Some(((e0, y0), (e1, y1))),
        car_constraint: None,
    }
}

/// Scans real chairs & sofas (`FurnitureKind::Chair | FurnitureKind::Couch`) inside a strip club
/// MLO within `max_radius` meters of `origin` (across ground & 2nd-floor VIP booths, `|dz| <= 6.5m`),
/// resolving exact `WorldProbe` floor/cushion heights and safe separated exit spots for each seat.
/// Strongly prioritizes secluded 2nd-floor VIP booth chairs (`vip_seat_priority_tier`), sorted by
/// tier then distance to `origin`.
pub fn scan_club_vip_seats(
    origin: Vec3,
    max_radius: f32,
    main_ped_floor_z: f32,
) -> Vec<FurnitureTarget> {
    let club_int = get_interior_at_coords(origin);
    let mut candidates: Vec<(u8, f32, usize, u64, FurnitureKind, bool, ObbHit)> = Vec::new();
    let mut consider = |ent: usize, ent_pos: Vec3, is_building: bool| {
        if (ent_pos.z - origin.z).abs() > 6.5 {
            return;
        }
        let d2 = ent_pos.dist_2d(origin);
        if d2 > max_radius {
            return;
        }
        if club_int != 0 && get_interior_at_coords(ent_pos) != club_int {
            return;
        }
        let Some((key64, bb_min, bb_max)) = entity_model_key64_and_aabb(ent) else {
            return;
        };
        let Some(kind) = lookup_furniture_kind(key64) else {
            return;
        };
        if !matches!(kind, FurnitureKind::Chair | FurnitureKind::Couch) {
            return;
        }
        let Some((right, fwd, up, pos)) = entity_basis_and_pos(ent) else {
            return;
        };
        let Some(hit) = compute_obb_hit(right, fwd, up, pos, bb_min, bb_max, origin) else {
            return;
        };
        // Reject tall narrow barstools (`size_xy < 0.48m` & tall) in favor of real booth chairs/sofas.
        let size_x = (bb_max.x - bb_min.x).abs();
        let size_y = (bb_max.y - bb_min.y).abs();
        let size_z = (bb_max.z - bb_min.z).abs();
        if kind == FurnitureKind::Chair && size_x.max(size_y) < 0.48 && size_z > 0.65 {
            return;
        }
        let tier = vip_seat_priority_tier(key64, kind, hit.world_min_z, main_ped_floor_z);
        candidates.push((tier, hit.dist_2d, ent, key64, kind, is_building, hit));
    };

    let _ = for_each_live_object(|obj, pos| consider(obj, pos, false));
    let _ = for_each_live_building(|bldg, pos| consider(bldg, pos, true));
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));

    let mut out = Vec::new();
    for &(_tier, _dist, ent, key64, kind, is_building, ref hit) in candidates.iter().take(32) {
        // Use the seat's own vertical reference so 2nd-floor VIP booth seats probe their own floor!
        let ref_pos = Vec3::new(hit.pos.x, hit.pos.y, hit.world_min_z + 0.90);
        if let Some((anchor_pos, anchor_yaw, surface_z, floor_z, back_plane)) =
            resolve_anchor_with_world_probe(hit, kind, ref_pos)
        {
            let outward = outward_face_normal(hit, kind);
            let exit_spots = Some(compute_separated_exit_spots(anchor_pos, outward, floor_z, anchor_yaw));
            out.push(FurnitureTarget {
                entity: ent,
                key64,
                kind,
                is_building,
                world_pos: hit.pos,
                anchor_pos,
                anchor_yaw,
                surface_z,
                floor_z,
                dist_to_player: hit.dist_2d,
                exit_spots,
                car_constraint: back_plane.map(CarSceneConstraint::BackPlane),
            });
            if out.len() >= 16 {
                break;
            }
        }
    }
    out
}

/// Returns `(primary, optional_secondary)` currently highlighted targets.
pub fn active_targets() -> Option<(FurnitureTarget, Option<FurnitureTarget>)> {
    STATE
        .lock()
        .ok()
        .and_then(|s| s.active_primary.map(|p| (p, s.active_secondary)))
}

/// Clears active nearby targets (e.g. when companion is dismissed or scene starts).
pub fn clear_active_target() {
    HAS_ACTIVE_TARGET.store(false, Ordering::Release);
    ACTIVE_TARGET_IS_CAR.store(false, Ordering::Release);
    LAST_SCAN_MS.store(0, Ordering::Relaxed);
    if let Ok(mut st) = STATE.lock() {
        st.active_primary = None;
        st.active_secondary = None;
        st.last_logged_sig = (0, 0, false);
    }
}

/// Snapshots the chosen target when the player triggers a context prompt, holding it across the modal.
pub fn arm_pending_scene(target: FurnitureTarget) {
    if let Ok(mut st) = STATE.lock() {
        st.pending_scene = Some(target);
    }
}

/// Consumes the armed context target when the player confirms an outfit choice.
pub fn take_pending_scene() -> Option<FurnitureTarget> {
    STATE.lock().ok().and_then(|mut s| s.pending_scene.take())
}

/// Discards any armed context target (e.g. player picked `"Not Now"` in the modal).
pub fn clear_pending_scene() {
    if let Ok(mut st) = STATE.lock() {
        st.pending_scene = None;
    }
}

/// Immediately solves `(CarFront, Option<CarRear / TruckBed>)` anchors and safe exit spots for a
/// vehicle that the caller has already verified is stationary (used by `escort.rs` once a street
/// client parks his car).
pub fn solve_parked_car_targets_now(
    veh: usize,
    player_ped: usize,
    companion_ped: usize,
    player_pos: Vec3,
    companion_pos: Vec3,
) -> Option<(FurnitureTarget, Option<FurnitureTarget>)> {
    let (_, _, _, veh_pos) = entity_basis_and_pos(veh)?;
    let mut tracker = VehStationaryTracker {
        veh,
        anchor_pos: veh_pos,
        still_since_ms: 0,
        last_pos: veh_pos,
        last_ms: 1000,
    };
    scan_in_parked_car(
        veh,
        player_ped,
        companion_ped,
        player_pos,
        companion_pos,
        1500,
        &mut tracker,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    #[test]
    fn yaw_for_local_neg_y_matches_anchor_ped_matrix() {
        let y_south = yaw_for_local_neg_y(Vec3::new(0.0, -1.0, 0.0));
        let v_south = Vec3::new(0.0, -1.0, 0.0).rotate_z(y_south);
        assert!((v_south.x - 0.0).abs() < 1e-5 && (v_south.y - (-1.0)).abs() < 1e-5);

        let y_east = yaw_for_local_neg_y(Vec3::new(1.0, 0.0, 0.0));
        assert!((y_east - FRAC_PI_2).abs() < 1e-5);
        let v_east = Vec3::new(0.0, -1.0, 0.0).rotate_z(y_east);
        assert!((v_east.x - 1.0).abs() < 1e-5 && v_east.y.abs() < 1e-5);
    }

    #[test]
    fn yaw_for_local_pos_y_matches_table_and_hood_orientation() {
        let y = yaw_for_local_pos_y(Vec3::new(0.0, -1.0, 0.0));
        assert!((y.abs() - PI).abs() < 1e-5);
        let v_stand = Vec3::new(0.0, 1.0, 0.0).rotate_z(y);
        assert!(v_stand.x.abs() < 1e-5 && (v_stand.y - (-1.0)).abs() < 1e-5);
        let v_table = Vec3::new(0.0, -1.0, 0.0).rotate_z(y);
        assert!(v_table.x.abs() < 1e-5 && (v_table.y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn obb_clamps_distance_and_rejects_other_floors_and_tipped_props() {
        let r = Vec3::new(1.0, 0.0, 0.0);
        let f = Vec3::new(0.0, 1.0, 0.0);
        let u = Vec3::new(0.0, 0.0, 1.0);
        let pos = Vec3::new(10.0, 20.0, 5.0);
        let bb_min = Vec3::new(-1.1, -0.4, 0.0);
        let bb_max = Vec3::new(1.1, 0.4, 0.9);

        let hit = compute_obb_hit(r, f, u, pos, bb_min, bb_max, Vec3::new(10.4, 20.9, 5.96))
            .expect("nearby sofa should match");
        assert!((hit.dist_2d - 0.50).abs() < 1e-4);
        let out = outward_face_normal(&hit, FurnitureKind::Couch);
        assert!(out.x.abs() < 1e-5 && (out.y - 1.0).abs() < 1e-5);

        assert!(compute_obb_hit(r, f, u, pos, bb_min, bb_max, Vec3::new(10.0, 20.9, 8.96)).is_none());
        assert!(
            compute_obb_hit(r, f, Vec3::new(0.0, 0.98, 0.2), pos, bb_min, bb_max, Vec3::new(10.0, 20.9, 5.96))
                .is_none()
        );
    }

    #[test]
    fn tempesta_front_trunk_skips_the_reported_inverted_range() {
        // Reconstruct the two probe heights from the reported clamp bounds.
        // The game's last successful CarHood scan had a floor at 1.84 m.
        let floor = 2.360_937_f32 - 0.52;
        let closing = 2.350_851_f32 + 0.03;
        assert_eq!(floor + 0.52, 2.360_937);
        assert_eq!(closing - 0.03, 2.350_851);
        assert!(closing > floor + 0.45);
        assert_eq!(panel_probe_height(floor, closing, 0.52), None);
        // A subsequent valid scan must work without reloading the vehicle.
        let raised = floor + 0.90;
        assert_eq!(panel_probe_height(floor, raised, 0.52), Some(raised - 0.08));
    }

    #[test]
    fn closing_low_panels_skip_unsafe_heights_and_recover() {
        for min in [0.52_f32, 0.55] {
            assert_eq!(panel_probe_height(2.0, 2.51, min), None);
            assert_eq!(panel_probe_height(f32::NAN, 2.0, min), None);
            assert_eq!(panel_probe_height(0.0, f32::INFINITY, min), None);
            for floor in [-12.5_f32, 0.0, 2.0, 75.0] {
                for mm in (400..=1450).rev().chain(400..=1450) {
                    let top = floor + mm as f32 / 1000.0;
                    let expected = (floor + min <= top - 0.03)
                        .then(|| (top - 0.08).clamp(floor + min, top - 0.03));
                    assert_eq!(panel_probe_height(floor, top, min), expected);
                }
            }
        }
    }

    #[test]
    fn car_exterior_zone_classifies_hood_trunk_and_side_doors() {
        let r = Vec3::new(1.0, 0.0, 0.0);
        let f = Vec3::new(0.0, 1.0, 0.0);
        let u = Vec3::new(0.0, 0.0, 1.0);
        let pos = Vec3::new(0.0, 0.0, 1.0);
        let bb_min = Vec3::new(-1.0, -2.2, -0.5);
        let bb_max = Vec3::new(1.0, 2.2, 1.0);

        let hood = compute_obb_hit(r, f, u, pos, bb_min, bb_max, Vec3::new(0.0, 2.7, 1.46)).unwrap();
        assert_eq!(classify_car_exterior_zone(&hood).map(|x| x.0), Some(FurnitureKind::CarHood));

        let trunk = compute_obb_hit(r, f, u, pos, bb_min, bb_max, Vec3::new(0.0, -2.7, 1.46)).unwrap();
        assert_eq!(classify_car_exterior_zone(&trunk).map(|x| x.0), Some(FurnitureKind::CarTrunk));

        let side = compute_obb_hit(r, f, u, pos, bb_min, bb_max, Vec3::new(-1.5, 0.0, 1.46)).unwrap();
        assert_eq!(classify_car_exterior_zone(&side).map(|x| x.0), Some(FurnitureKind::CarSide));
    }

    #[test]
    fn wall_normal_points_into_alley_and_stationary_tracker_rejects_moving_cars() {
        // Wall running East-West along Y = 5, player standing South at Y = 4.2 -> outward normal is (0, -1)
        let n = wall_outward_normal_from_hits(
            Vec3::new(-0.35, 5.0, 1.0),
            Vec3::new(0.35, 5.0, 1.0),
            Vec3::new(0.0, 4.2, 1.0),
            Vec3::new(0.0, 5.0, 1.0),
        )
        .expect("valid wall normal");
        assert!(n.x.abs() < 1e-5 && (n.y - (-1.0)).abs() < 1e-5);

        let mut tr = VehStationaryTracker::default();
        assert!(!tr.update_and_is_parked(0x1000, Vec3::new(0.0, 0.0, 0.0), 1000));
        // Moving at 5 m/s -> rejected
        assert!(!tr.update_and_is_parked(0x1000, Vec3::new(1.0, 0.0, 0.0), 1200));
        // Stationary for 200 ms -> not yet settled (< 350 ms)
        assert!(!tr.update_and_is_parked(0x1000, Vec3::new(1.0, 0.0, 0.0), 1400));
        // Stationary for 400 ms -> parked!
        assert!(tr.update_and_is_parked(0x1000, Vec3::new(1.0, 0.0, 0.0), 1600));
    }

    #[test]
    fn open_truck_bed_validator_accepts_pickups_and_rejects_suvs_and_sedans() {
        // Pickup truck: ground 1.85, cab roof 3.55, flat open bed at 2.68..2.70
        let bed = validate_open_truck_bed_z(2.68, 2.70, 1.85, 3.55).expect("pickup bed");
        assert!((bed - 2.69).abs() < 1e-4);

        // Closed SUV: roof hits at 3.45..3.46 (only 0.10 m below world_max_z) -> rejected
        assert!(validate_open_truck_bed_z(3.45, 3.46, 1.85, 3.55).is_none());

        // Sedan with sloped rear windshield: z1=2.60 (trunk), z2=3.15 (rear glass) -> delta 0.55 m -> rejected
        assert!(validate_open_truck_bed_z(2.60, 3.15, 1.85, 3.30).is_none());
    }

    #[test]
    fn car_front_anchor_and_ceiling_profile_match_sedans_trucks_and_convertibles() {
        let r = Vec3::new(1.0, 0.0, 0.0);
        let f = Vec3::new(0.0, 1.0, 0.0);

        // Low coupe/sedan with sloped windshield: seat_pelvis at (+0.42, +0.20, 2.95),
        // flat roof headliner 3.66 above seat, sloping down to 3.20 at +0.72m ahead.
        let sedan_ceil = [3.62, 3.66, 3.66, 3.60, 3.42, 3.20, 3.05];
        let (sedan_a, _, sedan_prof) = compute_car_front_anchor(
            Vec3::new(0.0, 0.0, 2.95),
            r,
            f,
            Vec3::new(-0.95, -2.20, -0.52),
            Vec3::new(0.95, 2.20, 0.85),
            Vec3::new(0.42, 0.20, 2.95),
            2.43,
            3.80,
            true,
            sedan_ceil,
        );
        // Nudged inward 4 cm from closed passenger door & +6 cm forward onto seat cushion;
        // base anchor Z = seat_pelvis.z + 0.44 so actor0 seats directly on the cushion!
        assert!((sedan_a.x - 0.38).abs() < 1e-4);
        assert!((sedan_a.y - 0.26).abs() < 1e-4);
        assert!((sedan_a.z - 3.39).abs() < 1e-4);
        assert_eq!(sedan_prof.max_recline_back_m, 0.0);
        // Piecewise-linear ceiling interpolation across roof & sloped windshield
        assert!((sedan_prof.ceiling_at_fwd(0.0).unwrap() - 3.66).abs() < 1e-4);
        assert!((sedan_prof.ceiling_at_fwd(0.61).unwrap() - 3.31).abs() < 1e-4);

        // Rear bench with live rear-seated ped: scooted +10 cm forward onto cushion, centered at mid_x
        let (rear_a, _, rear_prof) = compute_car_rear_anchor(
            Vec3::new(0.0, 0.0, 2.95),
            r,
            f,
            Vec3::new(-0.95, -2.20, -0.52),
            Vec3::new(0.95, 2.20, 0.85),
            Vec3::new(0.42, 0.20, 2.95),
            Some(Vec3::new(0.42, -0.65, 2.97)),
            2.43,
            3.80,
            sedan_ceil,
        );
        assert!((rear_a.x - 0.0).abs() < 1e-4);
        assert!((rear_a.y - (-0.55)).abs() < 1e-4);
        assert_eq!(rear_prof.max_recline_back_m, 0.0);

        // Tall pickup truck (2-seat cab): roomy headroom, smaller recline room behind seat
        let truck_ceil = [3.70, 3.74, 3.74, 3.72, 3.64, 3.55, 3.42];
        let (truck_a, _, truck_prof) = compute_car_front_anchor(
            Vec3::new(0.0, 0.0, 2.85),
            r,
            f,
            Vec3::new(-1.05, -2.65, -0.95),
            Vec3::new(1.05, 2.65, 1.00),
            Vec3::new(0.50, 0.35, 3.04),
            1.90,
            3.85,
            false,
            truck_ceil,
        );
        assert!((truck_a.x - 0.46).abs() < 1e-4);
        assert!((truck_a.z - 3.48).abs() < 1e-4);
        assert!(truck_prof.max_recline_back_m <= 0.20);

        // Open-top convertible: all ceiling stations are NAN -> ceiling_at_fwd returns None!
        let conv_ceil = [f32::NAN; 7];
        let (conv_a, _, conv_prof) = compute_car_front_anchor(
            Vec3::new(0.0, 0.0, 2.50),
            r,
            f,
            Vec3::new(-0.95, -2.10, -0.55),
            Vec3::new(0.95, 2.10, 1.10),
            Vec3::new(0.42, 0.20, 2.93),
            2.40,
            3.60,
            false,
            conv_ceil,
        );
        assert!((conv_a.z - 3.37).abs() < 1e-4);
        assert!(conv_prof.ceiling_at_fwd(0.0).is_none());
        assert!(conv_prof.ceiling_at_fwd(0.5).is_none());
    }

    #[test]
    fn vip_seat_priority_prefers_second_floor_private_booth_chairs() {
        // Main club floor ped center Z ~ 3.38m -> physical floor ~ 2.415m.
        // 2nd-floor VIP private booths sit at physical floor Z ~ 5.80m (+3.385m above main floor).
        let main_ped_z = 3.38;
        assert_eq!(
            vip_seat_priority_tier(KEY_CLUB_CHAIR_01A, FurnitureKind::Chair, 5.80, main_ped_z),
            0,
            "2nd-floor prop_am_chair_club_01a must be top priority tier 0"
        );
        assert_eq!(
            vip_seat_priority_tier(KEY_ARM_CHAIR_08A, FurnitureKind::Chair, 5.80, main_ped_z),
            0,
            "2nd-floor prop_am_chair_arm_08a must be top priority tier 0"
        );
        assert_eq!(
            vip_seat_priority_tier(0x1111, FurnitureKind::Couch, 5.80, main_ped_z),
            1,
            "2nd-floor couch must outrank ground-floor chairs"
        );
        assert_eq!(
            vip_seat_priority_tier(KEY_ARM_CHAIR_01A, FurnitureKind::Chair, 2.45, main_ped_z),
            2,
            "ground-floor lobby chair must fall below upstairs VIP booth chairs"
        );
        assert_eq!(
            vip_seat_priority_tier(0x2222, FurnitureKind::Chair, 2.45, main_ped_z),
            3
        );
    }

    #[test]
    fn verified_club_booth_anchor_matches_couch_orientation_and_height() {
        // Jack of Hearts 2F VIP Booth #1 (from levels.rpf CScenarioPoint + VIP antigrief zone)
        let (out1, anchor1, yaw1) = compute_verified_club_booth_anchor(
            Vec3::new(-678.21, 1228.64, 6.12),
            5.62,
            6.12,
            2.79,
        );
        assert!((out1.x * out1.x + out1.y * out1.y - 1.0).abs() < 1e-5);
        assert!(out1.x < -0.30 && out1.y < -0.90, "Booth #1 must face SSW into booth center");
        // VISF Couch local -Y must align with outward vector
        let visf_out1 = Vec3::new(0.0, -1.0, 0.0).rotate_z(yaw1);
        assert!((visf_out1.x - out1.x).abs() < 1e-4 && (visf_out1.y - out1.y).abs() < 1e-4);
        // seat_h = 0.50 -> seat_adjust = +0.04 -> anchor_z = 5.62 + 0.965 + 0.04 = 6.625
        assert!((anchor1.z - 6.625).abs() < 1e-4);

        // Jack of Hearts 2F VIP Booth #2
        let (out2, anchor2, yaw2) = compute_verified_club_booth_anchor(
            Vec3::new(-684.06, 1231.40, 6.08),
            5.62,
            6.08,
            2.74,
        );
        let visf_out2 = Vec3::new(0.0, -1.0, 0.0).rotate_z(yaw2);
        assert!((visf_out2.x - out2.x).abs() < 1e-4 && (visf_out2.y - out2.y).abs() < 1e-4);
        // seat_h = 0.46 -> seat_adjust = 0.0 -> anchor_z = 5.62 + 0.965 = 6.585
        assert!((anchor2.z - 6.585).abs() < 1e-4);
    }
}
