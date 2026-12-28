//! Mandy Bootycall Companion Spawner, Follower/Vehicle AI & Safehouse Hangout Controller
//! (Milestones 3 & 4 of `notes/mandy-bootycall-plan.md`).
//!
//! 100% native in-game integration — zero fake stand-ins, zero savegame mutation:
//! - Consumes `phone::take_invite_accepted()` after Jason texts Mandy via native WhatUp!.
//! - Streams `cs_mandy` (`0x9546_0BFD_B390_7738`) via 2-stage TLS-free `CModelRequest` + `strModelRequest`.
//! - Spawns `cs_mandy` in her stock default outfit via `CPedFactory::CreatePedDirect` (`[params+8] = 0x22`).
//! - Attaches a live native `CBlipManager` companion blip (`"Mandy"`, `blip_ambient_partner`) + GPS road route.
//! - **Mode A (Jason > 80 m from Key Lento Safehouse):** Mandy waits outside her Key Lento house
//!   (`[-2207.06, -5453.07, 3.82]`) with a GPS route; when Jason arrives within 28 m she joins Jason's
//!   native `PLAYER_GROUP` (`CPedGroup` + `CPedGroupIntelligence` + `CTaskFollowLeaderInFormation`) so the
//!   engine natively handles her on-foot navmesh following and vehicle boarding/exiting.
//! - **Mode B (Jason <= 80 m from Key Lento Safehouse):** Mandy spawns at ground level right at the foot
//!   of Jason's crib stairs (`[-2356.7, -5524.9, 3.0]`, falling back to the south yard `[-2343.5, -5542.8, 2.9]`
//!   if Jason is already standing downstairs near the stairs) and immediately joins Jason's native
//!   `PLAYER_GROUP` so she walks right up the stairs to him in ~5 seconds via navmesh.
//! - Inside Jason's Key Lento Safehouse (or any Leonida safehouse zone), displays the game's native
//!   bottom-right `CUiPrompt` prompts (`"Spend Time With Mandy"` `[Y/E]` and `"Send Mandy Home"` `[X/G]`).
//! - Launches the existing paired intimacy scene with `from_mandy_sink = false` (zero Pipework pause hooks),
//!   restores stock outfits atomically via `undress.rs`, and cleans up cleanly on dismissal or any abort.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::math::Vec3;
use crate::rva::{
    ActiveProtagonist, DEFAULT_NAVMESH_FINAL_HEADING, GroupId16, JASON_MODEL_KEY, LUCIA_MODEL_KEY, MANDY_MODEL_KEY,
    MANDY_PIPEWORK_OUTFIT_ID, MANDY_PROMPT_NAME_HASH, PinnedPedModelReq, TASK_ID_CONTROL_MOVEMENT, active_protagonist,
    add_native_blip_modifier_locked, clear_native_blip_route_locked,
    clear_ped_tasks_primary_locked, clear_ped_tasks_real_locked,
    configure_companion_ped_locked, create_native_blip_at_coords_locked, default_model_look,
    entity_handle, entity_world_pos, find_model_look_by_outfit, for_each_live_ped, get_interior_at_coords,
    get_ped_group_index_locked, has_look_loaded, interior_proxy_info, is_jason_ped, is_lucia_ped, is_on_mission,
    is_ped_dead_or_dying, is_ped_in_group_of_locked, is_ped_live, is_ped_model, is_ped_task_active,
    is_pipework_completed, local_player_ped, ped_current_vehicle, ped_model_key64, probe_floor_stand_pos,
    queue_destroy_entity_locked, remove_native_blip_locked, remove_ped_from_group_locked,
    scan_same_floor_doors, set_entity_coords_locked, set_group_formation_locked,
    set_group_separation_range_locked, set_native_blip_coords_locked, set_native_blip_route_locked,
    set_native_gps_blip_locked, set_ped_as_group_member_locked,
    set_ped_never_leaves_group_locked,
    set_ped_prompt_name_hash_locked, spawn_world_ped_stock_locked,
    task_follow_nav_mesh_to_coord_locked, task_leave_vehicle_locked, task_wander_standard_locked,
    unconfigure_companion_ped_locked,
};
use crate::undress::{FemaleNudeProfile, MaleNudeProfile};

/// Describes any companion summoned through VISF (Mandy, Story Males, Fappages strippers, or Pester dates).
#[derive(Clone, Copy, Debug)]
pub struct CompanionSpec {
    pub display_name: &'static str,
    pub model_key: u64,
    pub outfit_id: Option<u32>,
    pub prompt_name_hash: u32,
    pub pickup_pos: Vec3,
    pub pickup_area_name: &'static str,
    pub requires_pipework: bool,
    pub is_mandy_bootycall: bool,
    /// Cash fee in USD deducted from the player's real the Xbox title Green Wallet on dismissal (`0` for story/Pester),
    /// OR earned by Lucia when `is_paying_client == true`.
    pub rate_usd: u32,
    /// When `true`, this companion is a paying incall client booked via Lucia's reversed Fappages listing:
    /// completing a Pole Show, Private Couch Lap Dance, or Full VIP VISF session CREDITS real cash to Lucia,
    /// and `"Send Home"` NEVER deducts cash from Lucia.
    pub is_paying_client: bool,
    /// Optional preferred incall request type when `is_paying_client == true`.
    pub client_request_kind: Option<crate::fappages::ClientRequestKind>,
    pub nude_profile: FemaleNudeProfile,
    /// When `Some`, this companion is a male (`mr1`) ped and uses `MaleNudeProfile` instead of `nude_profile`.
    pub male_nude_profile: Option<MaleNudeProfile>,
}

impl CompanionSpec {
    #[inline]
    pub const fn is_male(&self) -> bool {
        self.male_nude_profile.is_some()
    }

    /// Mandy's exact verified Pipework / Key Lento Bootycall profile (100% preserved).
    pub const fn mandy() -> Self {
        Self {
            display_name: "Mandy",
            model_key: MANDY_MODEL_KEY,
            outfit_id: Some(MANDY_PIPEWORK_OUTFIT_ID),
            prompt_name_hash: MANDY_PROMPT_NAME_HASH,
            pickup_pos: MANDY_HOUSE_PICKUP_POS,
            pickup_area_name: "her place in Key Lento",
            requires_pipework: true,
            is_mandy_bootycall: true,
            rate_usd: 0,
            is_paying_client: false,
            client_request_kind: None,
            nude_profile: FemaleNudeProfile::mandy(),
            male_nude_profile: None,
        }
    }
}

// ============================================================================
// Verified Landmarks & Player Safehouse Zones (`data.rpf/2e55b32423e42a7f.zmt`)
// ============================================================================

/// Mandy's Key Lento house exterior pickup spot (clear of porch walls).
pub const MANDY_HOUSE_PICKUP_POS: Vec3 = Vec3::new(-2207.06, -5453.07, 3.82);

/// Jason's Key Lento Safehouse primary interior center, safehouse east wing, and verified ground-level
/// navmesh walk-up / exit coordinates measured from live `CPedGroup` navmesh traversal around the crib.
pub const JASON_CRIB_CENTER: Vec3 = Vec3::new(-2350.60, -5530.50, 7.90);
pub const JASON_CRIB_EAST_DRIVEWAY: Vec3 = Vec3::new(-2325.00, -5529.00, 6.00);
pub const JASON_CRIB_STAIRS_FOOT: Vec3 = Vec3::new(-2356.70, -5524.90, 3.00);
pub const JASON_CRIB_SOUTH_YARD: Vec3 = Vec3::new(-2343.50, -5542.80, 2.90);
pub const JASON_CRIB_DISMISS_STREET: Vec3 = Vec3::new(-2324.80, -5517.50, 3.00);

/// Mode B threshold: if Jason is already within 80 m of his Key Lento Safehouse when texting Mandy,
/// she walks right up outside his crib instead of making him drive across Key Lento to pick her up.
pub const MODE_B_HOME_RADIUS_M: f32 = 80.0;

/// Distance at which Mandy switches from waiting at her house (Mode A) to actively following Jason.
const PICKUP_ENGAGE_DIST_M: f32 = 28.0;

/// Distance from Mandy's Key Lento house within which Mode A streams and spawns `cs_mandy` so
/// collision/population streaming around her house is guaranteed loaded first.
pub const PICKUP_SPAWN_RADIUS_M: f32 = 120.0;

/// Maximum time Jason has to arrive for a Mode A pickup before it expires cleanly (ms).
const PICKUP_TIMEOUT_MS: u64 = 20 * 60 * 1000;

/// Distance within which native crib `CUiPrompt`s appear when both Jason & Mandy are on foot in a safehouse.
const CRIB_PROMPT_DIST_M: f32 = 4.2;

/// Separation range set on Jason's `PLAYER_GROUP` (`CPedGroup + 0x101C`) before adding Mandy,
/// since `SET_PED_AS_GROUP_MEMBER` (`0x144BE21E0`) checks `IsWithinSeparationRange` (`0x144151920`).
const PLAYER_GROUP_SEPARATION_M: f32 = 250.0;

/// Abandon distance once Mandy is actively following Jason (meters).
const ABANDON_FOLLOW_DIST_M: f32 = 450.0;

/// Maximum wait for 2-stage model streaming before aborting cleanly (ms).
const MODEL_STREAM_TIMEOUT_MS: u64 = 15_000;

/// Maximum time Mandy walks away during dismissal before clean `QueueDestroy` (ms).
const DISMISS_MAX_MS: u64 = 25_000;

/// Distance Mandy walks away during dismissal before clean `QueueDestroy` (meters).
const DISMISS_DESPAWN_DIST_M: f32 = 38.0;

/// Verified player safehouses from `the Xbox title\data.rpf/2e55b32423e42a7f.zmt` (`map_interiors_attr`)
/// plus all 5 verified story safehouses from `levels.rpf` / `common.rpf`.
pub const PLAYER_SAFEHOUSE_ZONES: &[(&str, [f32; 3], f32)] = &[
    ("Jason's Key Lento Safehouse (Main)", [-2350.60, -5530.50, 7.90], 24.0),
    ("Jason's Key Lento Safehouse (East)", [-2325.00, -5529.00, 6.00], 14.0),
    ("Keys / Vice Safehouse #1", [-371.54, -1855.43, 5.74], 36.0),
    ("Northern Safehouse #2", [1388.97, 7072.27, 16.90], 32.0),
    ("Bayside Safehouse #3", [503.48, 1290.02, 2.00], 38.0),
    ("Upscale Safehouse #4", [-2159.74, -166.06, 4.15], 42.0),
    ("Apartment Safehouse #5", [-163.35, 1523.78, 2.17], 32.0),
    ("Port Gellhorn Safehouse #6", [-2884.47, 639.32, 3.95], 38.0),
    ("Keys Trailer Safehouse #7", [1582.48, -7247.69, 8.98], 35.0),
    ("Motel Safehouse #8", [606.45, -1418.48, 3.48], 32.0),
    ("The Y Hotel Safehouse (Lobby)", [1968.26, 1580.61, 3.60], 55.0),
    ("The Y Hotel Safehouse (2F Suite)", [1942.59, 1584.75, 72.03], 35.0),
    ("Starlet Motel Safehouse", [-5345.00, 3454.00, 65.80], 45.0),
    ("Billionaire Penthouse Safehouse", [0.47, -943.63, 183.33], 45.0),
    ("Crosstown Story Apartment (nm16)", [-475.00, 1232.06, 11.10], 28.0),
    // Room floor seen in play (elevator foyer at (1994.3, 1583.8, 25.7)); the lobby zone stops at z 19.6.
    ("The Y Hotel Safehouse (Room Floor)", [2003.00, 1592.00, 25.80], 30.0),
];

/// Exact 64-bit `CInteriorProxy[+0x00]` keys of player/story safehouses verified in `the Xbox title\levels.rpf`.
pub const KNOWN_SAFEHOUSE_ARCH_KEYS: &[u64] = &[
    0x4F1C_E0D3_E649_D2BA, // ky35_hse_1_gfa_bespoke (Jason's Key Lento Safehouse)
    0x1566_A508_06E7_DA39, // nb15b_hot_1_gfa_bespoke (The Y Hotel Safehouse Lobby)
    0xB47B_F322_4F31_31C0, // nb15b_hot_1_f2 (The Y Hotel Safehouse 2F Suite)
    0x2186_FA83_11CC_554B, // lo_int101_mot_1_gfa_bespoke (Starlet Motel Safehouse A)
    0x9696_5AA3_D1BF_2DA9, // lo_int101_mot_1_gfb_bespoke (Starlet Motel Safehouse B)
    0x11FF_7832_FCA6_0BC2, // bk04_apt_1_gfa_bespoke (Billionaire Penthouse Safehouse)
    0xAE53_9E55_AEBE_E456, // nm16_apt_1_gfa_bespoke (Crosstown Story Apartment)
];

/// Vertical half-range for Mode B safehouse matching so street level underneath a high-rise
/// penthouse (`Z = 183.33`) or 2F suite (`Z = 72.03`) never falsely matches the upper floor.
const MODE_B_VERTICAL_TOLERANCE_M: f32 = 24.0;

/// Duration (ms) a companion must remain stranded on a different floor/exterior while the player
/// is inside a multi-floor safehouse interior before Mode A elevator/stair catch-up brings them
/// to the floor's verified entrance doorway/foyer.
const ELEVATOR_CATCHUP_DELAY_MS: u64 = 4_000;

/// Maximum time (ms) a companion walks toward an apartment/hotel doorway during interior dismissal
/// before cleanly despawning out the door.
const INTERIOR_DISMISS_MAX_MS: u64 = 12_000;

#[inline]
pub fn is_known_safehouse_arch_key(arch_key: u64) -> bool {
    arch_key != 0 && KNOWN_SAFEHOUSE_ARCH_KEYS.contains(&arch_key)
}

/// Verified native in-game blip style, sprite & modifier hashes (`mod-burglary/src/burglary.rs` & `6d1cc0f2d54799bb.ztd`).
const BLIP_STYLE_OBJECTIVE: u32 = joaat_ci("BLIP_STYLE_OBJECTIVE");
const BLIP_SPRITE_PARTNER: u32 = joaat_ci("blip_ambient_partner");
const BLIP_MODIFIER_GPS_WAYPOINT: u32 = 0x17A6_64B2;

const fn joaat_ci(s: &str) -> u32 {
    let bytes = s.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let mut b = bytes[i];
        if b >= b'A' && b <= b'Z' {
            b += 32;
        }
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    h
}

/// Returns true if `pos` is inside any verified Leonida player safehouse zone (including Jason's Key Lento Safehouse).
pub fn is_in_any_safehouse(pos: Vec3) -> bool {
    for &(_, c, rad) in PLAYER_SAFEHOUSE_ZONES {
        let dx = pos.x - c[0];
        let dy = pos.y - c[1];
        if dx * dx + dy * dy <= rad * rad && (pos.z - c[2]).abs() <= 16.0 {
            return true;
        }
    }
    false
}

/// Live-engine safehouse check combining the 16 static `PLAYER_SAFEHOUSE_ZONES` with live
/// `CInteriorProxy` archetype matching against all 7 `KNOWN_SAFEHOUSE_ARCH_KEYS`.
pub fn is_in_any_safehouse_live(pos: Vec3) -> bool {
    if is_in_any_safehouse(pos) {
        return true;
    }
    let h = get_interior_at_coords(pos);
    if h > 0 {
        if let Some((arch_key, _, _)) = interior_proxy_info(h) {
            if is_known_safehouse_arch_key(arch_key) {
                return true;
            }
        }
    }
    false
}

#[inline]
fn is_near_key_lento_crib(pos: Vec3) -> bool {
    pos.dist_2d(JASON_CRIB_CENTER).min(pos.dist_2d(JASON_CRIB_EAST_DRIVEWAY)) <= MODE_B_HOME_RADIUS_M
}

/// Returns true if `pos` is specifically inside Jason's Key Lento Safehouse (main stilt house or east wing).
#[cfg(test)]
pub fn is_in_jasons_key_lento_safehouse(pos: Vec3) -> bool {
    for &(_, c, rad) in &PLAYER_SAFEHOUSE_ZONES[..2] {
        let dx = pos.x - c[0];
        let dy = pos.y - c[1];
        if dx * dx + dy * dy <= rad * rad && (pos.z - c[2]).abs() <= 16.0 {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnMode {
    /// Mode A: Player is away from home (> 80 m) -> companion waits at their pickup spot.
    PickupAtMandyHouse,
    /// Mode B: Player is already at/near a safehouse (<= 80 m) -> companion walks up to the crib/apartment.
    WalkUpAtJasonsCrib,
}

/// Pure helper selecting Mode A (pickup at companion's spot) vs Mode B (walk up at the player's
/// safehouse) across all 16 verified Leonida `PLAYER_SAFEHOUSE_ZONES` with vertical floor guard.
pub fn select_spawn_mode(player_pos: Vec3) -> SpawnMode {
    if is_near_key_lento_crib(player_pos) {
        return SpawnMode::WalkUpAtJasonsCrib;
    }
    for &(_, c, _) in &PLAYER_SAFEHOUSE_ZONES[2..] {
        let center = Vec3::new(c[0], c[1], c[2]);
        if player_pos.dist_2d(center) <= MODE_B_HOME_RADIUS_M
            && (player_pos.z - c[2]).abs() <= MODE_B_VERTICAL_TOLERANCE_M
        {
            return SpawnMode::WalkUpAtJasonsCrib;
        }
    }
    SpawnMode::PickupAtMandyHouse
}

/// Live-engine Mode A vs Mode B selector (covers all 16 `PLAYER_SAFEHOUSE_ZONES` plus any live
/// `CInteriorProxy` matching `KNOWN_SAFEHOUSE_ARCH_KEYS`).
pub fn select_spawn_mode_live(player_pos: Vec3) -> SpawnMode {
    if select_spawn_mode(player_pos) == SpawnMode::WalkUpAtJasonsCrib || is_in_any_safehouse_live(player_pos) {
        SpawnMode::WalkUpAtJasonsCrib
    } else {
        SpawnMode::PickupAtMandyHouse
    }
}

/// Returns `(blip_label, gps_coords)` for the nearest Leonida safehouse to `player_pos` for Mode A
/// post-pickup GPS routing. Uses `JASON_CRIB_DISMISS_STREET` for Jason's Key Lento Safehouse and
/// routes multi-floor hotel suites to their street-level lobby entrance.
pub fn nearest_safehouse_for_gps(player_pos: Vec3, owner: ActiveProtagonist) -> (&'static str, Vec3) {
    let mut best_dist = player_pos.dist_2d(JASON_CRIB_CENTER).min(player_pos.dist_2d(JASON_CRIB_EAST_DRIVEWAY));
    let mut best_label = match owner {
        ActiveProtagonist::Jason => "Jason's Place",
        ActiveProtagonist::Lucia => "Your Place",
    };
    let mut best_pos = JASON_CRIB_DISMISS_STREET;

    for &(name, c, _) in &PLAYER_SAFEHOUSE_ZONES[2..] {
        // Route arrivals at either upper floor to the same street-level lobby.
        if name.contains("2F Suite") || name.contains("Room Floor") {
            continue;
        }
        let target = Vec3::new(c[0], c[1], c[2]);
        let d = player_pos.dist_2d(target);
        if d < best_dist {
            best_dist = d;
            best_label = "Your Place";
            best_pos = target;
        }
    }
    (best_label, best_pos)
}

/// Pure helper picking a clean ground-level Mode B spawn point outside whichever Leonida safehouse
/// the player is currently at or near.
///
/// For Jason's Key Lento Safehouse (`zones[0..2]`): preserves the exact proven `JASON_CRIB_STAIRS_FOOT` /
/// `JASON_CRIB_SOUTH_YARD` logic. For any other verified Leonida safehouse (`zones[2..]`), prefers
/// zones on the player's vertical band (`|dz| <= 24 m`) and spawns ~15 m outside the safehouse center
/// opposite the player so the companion walks up cleanly out of view.
pub fn choose_mode_b_spawn(player_pos: Vec3) -> Vec3 {
    if is_near_key_lento_crib(player_pos) {
        let at_ground_level = (player_pos.z - JASON_CRIB_STAIRS_FOOT.z).abs() < 2.2;
        return if at_ground_level && player_pos.dist_2d(JASON_CRIB_STAIRS_FOOT) < 10.0 {
            JASON_CRIB_SOUTH_YARD
        } else {
            JASON_CRIB_STAIRS_FOOT
        };
    }
    let nearest = PLAYER_SAFEHOUSE_ZONES[2..]
        .iter()
        .filter(|&&(_, c, _)| (player_pos.z - c[2]).abs() <= MODE_B_VERTICAL_TOLERANCE_M)
        .min_by(|a, b| {
            let da = player_pos.dist_2d(Vec3::new(a.1[0], a.1[1], a.1[2]));
            let db = player_pos.dist_2d(Vec3::new(b.1[0], b.1[1], b.1[2]));
            da.total_cmp(&db)
        })
        .or_else(|| {
            PLAYER_SAFEHOUSE_ZONES[2..].iter().min_by(|a, b| {
                let da = player_pos.dist(Vec3::new(a.1[0], a.1[1], a.1[2]));
                let db = player_pos.dist(Vec3::new(b.1[0], b.1[1], b.1[2]));
                da.total_cmp(&db)
            })
        });
    if let Some((_, c, _)) = nearest {
        let center = Vec3::new(c[0], c[1], c[2]);
        let dx = center.x - player_pos.x;
        let dy = center.y - player_pos.y;
        let len = (dx * dx + dy * dy).sqrt();
        let (ux, uy) = if len > 1.0 { (dx / len, dy / len) } else { (1.0, 0.0) };
        let candidate = Vec3::new(center.x + ux * 15.0, center.y + uy * 15.0, c[2]);
        if candidate.dist_2d(player_pos) >= 12.0 {
            return candidate;
        }
        return Vec3::new(player_pos.x - ux * 15.0, player_pos.y - uy * 15.0, c[2]);
    }
    JASON_CRIB_STAIRS_FOOT
}

/// Crosstown Story Apartment (`nm16_apt_1_gfa_bespoke`, `arch_key = 0xAE53_9E55_AEBE_E456`)
/// verified inside open foyer/hallway spots (strictly on the INSIDE apartment side of the locked
/// front entrance door at `(-481.75, 1223.92, 7.09)`, proven by live companion walk paths).
const CROSSTOWN_APT_ARCH_KEY: u64 = 0xAE53_9E55_AEBE_E456;
const CROSSTOWN_APT_FOYER_INSIDE: Vec3 = Vec3::new(-479.40, 1227.70, 8.05);
const CROSSTOWN_APT_HALL_FALLBACK: Vec3 = Vec3::new(-475.00, 1232.00, 8.05);
const CROSSTOWN_APT_FRONT_DOOR: Vec3 = Vec3::new(-481.75, 1223.92, 7.09);

/// Pure geometric helper: returns `true` when candidate spawn `stand` is on the player-facing side
/// of `door_pos` (positive dot product along XY), preventing spawns on the locked/exterior/alcove
/// side behind a front door.
#[inline]
pub(crate) fn is_on_player_side_of_door(door_pos: Vec3, stand: Vec3, player_pos: Vec3) -> bool {
    let sx = stand.x - door_pos.x;
    let sy = stand.y - door_pos.y;
    let px = player_pos.x - door_pos.x;
    let py = player_pos.y - door_pos.y;
    sx * px + sy * py > 0.0
}

/// Finds a guaranteed open same-interior floor spot `2.5..5.5m` from `ppos` with unobstructed
/// chest-height line-of-sight (`probe_world_ray`), used for interior stuck-spawn auto-rescue.
fn resolve_open_same_room_spot(ppos: Vec3, player_int: i32, occupied: &[Vec3]) -> Option<Vec3> {
    if player_int <= 0 {
        return None;
    }
    let p_chest = Vec3::new(ppos.x, ppos.y, ppos.z + 0.35);
    let mut best: Option<(f32, Vec3)> = None;
    for &radius in &[5.5f32, 4.5, 3.5, 2.6] {
        for k in 0..16 {
            let ang = (k as f32) * (std::f32::consts::TAU / 16.0);
            let cx = ppos.x + ang.cos() * radius;
            let cy = ppos.y + ang.sin() * radius;
            if get_interior_at_coords(Vec3::new(cx, cy, ppos.z)) != player_int {
                continue;
            }
            let Some(stand) = probe_floor_stand_pos(cx, cy, ppos.z) else {
                continue;
            };
            if get_interior_at_coords(stand) != player_int || (stand.z - ppos.z).abs() > 1.2 {
                continue;
            }
            let s_chest = Vec3::new(stand.x, stand.y, stand.z + 0.35);
            if crate::rva::probe_world_ray(p_chest, s_chest, crate::rva::WORLD_PROBE_FLAGS_MAP).is_some() {
                continue;
            }
            if occupied.iter().any(|p| p.dist(stand) < 0.85) { continue; }
            let dist = stand.dist_2d(ppos);
            if dist >= 2.2 && best.map_or(true, |(bd, _)| dist > bd) {
                best = Some((dist, stand));
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.map(|(_, pos)| pos)
}

/// Resolves a verified same-floor doorway/foyer spawn position inside `player_int` using live
/// `CDoorSystemData::sm_Pool` + `GetInteriorAtCoords` + `WorldProbe` floor/headroom validation:
/// 0. Verified Crosstown Story Apartment inside foyer (`(-479.40, 1227.70)` — strictly inside the
///    locked front entrance door so companions NEVER trap behind `(-480.80, 1222.97)`).
/// 1. Unlocked entrance door on the player's floor (one side inside `player_int`, opposite outside) ->
///    spawns on the verified player-facing inside foyer side (`1.25 m` in) so the companion walks straight in.
/// 2. Locked entrance/elevator door on the player's floor (e.g., high-rise penthouse elevator door) ->
///    spawns on the verified player-facing inside foyer side (`1.35 m` in) with unobstructed clearance.
/// 3. Any unlocked interior door on the player's floor (`>= 2.8 m` from player, preferring farther).
/// 4. Same-`CInteriorProxy` radial foyer scan (`10..2.4 m`, 16 directions, solid floor + clear headroom).
///
/// Returns `(spawn_pos, optional_exit_door_pos)` or `None` if no valid solid same-interior floor exists.
fn resolve_interior_entry_point(ppos: Vec3, player_int: i32) -> Option<(Vec3, Option<Vec3>)> {
    if player_int <= 0 {
        return None;
    }

    // Tier 0: Verified Crosstown Story Apartment inside foyer (strictly inside the locked front door).
    if let Some((arch_key, _, _)) = interior_proxy_info(player_int) {
        if arch_key == CROSSTOWN_APT_ARCH_KEY {
            let candidates = if ppos.dist_2d(CROSSTOWN_APT_FOYER_INSIDE) >= 3.0 {
                [CROSSTOWN_APT_FOYER_INSIDE, CROSSTOWN_APT_HALL_FALLBACK]
            } else {
                [CROSSTOWN_APT_HALL_FALLBACK, CROSSTOWN_APT_FOYER_INSIDE]
            };
            for cand in candidates {
                if let Some(stand) = probe_floor_stand_pos(cand.x, cand.y, ppos.z) {
                    if get_interior_at_coords(stand) == player_int && (stand.z - ppos.z).abs() <= 1.5 {
                        tracing::info!(
                            "intimacy/bootycall: interior entry resolved via verified Crosstown apartment foyer (int={player_int}, dist={:.1}m, pos=({:.2},{:.2},{:.2}))",
                            stand.dist_2d(ppos),
                            stand.x,
                            stand.y,
                            stand.z
                        );
                        return Some((stand, Some(CROSSTOWN_APT_FRONT_DOOR)));
                    }
                }
            }
        }
    }

    let doors = scan_same_floor_doors(ppos, 28.0, 2.4);
    let mut tier1_unlocked_entrance: Option<(f32, Vec3, Vec3)> = None;
    let mut tier2_locked_entrance: Option<(f32, Vec3, Vec3)> = None;
    let mut tier3_unlocked_interior: Option<(f32, Vec3, Vec3)> = None;

    for (dpos, fwd, locked) in doors {
        let right = Vec3::new(fwd.y, -fwd.x, 0.0);
        for axis in [fwd, right] {
            if axis.len_sq() < 0.25 {
                continue;
            }
            for sign in [1.0f32, -1.0f32] {
                let offset = if locked { 1.35 } else { 1.25 };
                let inside_xy = Vec3::new(dpos.x + axis.x * sign * offset, dpos.y + axis.y * sign * offset, ppos.z);
                let outside_probe = Vec3::new(dpos.x - axis.x * sign * 2.1, dpos.y - axis.y * sign * 2.1, ppos.z);
                if get_interior_at_coords(inside_xy) != player_int {
                    continue;
                }
                let Some(stand) = probe_floor_stand_pos(inside_xy.x, inside_xy.y, ppos.z) else {
                    continue;
                };
                if get_interior_at_coords(stand) != player_int {
                    continue;
                }
                // Never spawn on the closed/exterior/alcove side behind a locked entrance door!
                if locked && !is_on_player_side_of_door(dpos, stand, ppos) {
                    continue;
                }
                // Require at least 0.85m of unobstructed chest-height clearance toward the player
                // so the companion doesn't spawn pinned inside a doorframe or closet wall.
                let to_p = Vec3::new(ppos.x - stand.x, ppos.y - stand.y, 0.0);
                let to_p_len = to_p.len_sq().sqrt();
                if to_p_len > 1.0 {
                    let step = Vec3::new(
                        stand.x + (to_p.x / to_p_len) * 0.85,
                        stand.y + (to_p.y / to_p_len) * 0.85,
                        stand.z + 0.35,
                    );
                    let start = Vec3::new(stand.x, stand.y, stand.z + 0.35);
                    if crate::rva::probe_world_ray(start, step, crate::rva::WORLD_PROBE_FLAGS_MAP).is_some() {
                        continue;
                    }
                }
                let dist = stand.dist_2d(ppos);
                let is_entrance = get_interior_at_coords(outside_probe) != player_int;
                if is_entrance && dist >= 2.2 && dist <= 22.0 {
                    if !locked {
                        if tier1_unlocked_entrance.map_or(true, |(best_d, _, _)| dist > best_d) {
                            tier1_unlocked_entrance = Some((dist, stand, dpos));
                        }
                    } else if tier2_locked_entrance.map_or(true, |(best_d, _, _)| dist > best_d) {
                        tier2_locked_entrance = Some((dist, stand, dpos));
                    }
                } else if !locked && dist >= 2.8 && dist <= 18.0 {
                    if tier3_unlocked_interior.map_or(true, |(best_d, _, _)| dist > best_d) {
                        tier3_unlocked_interior = Some((dist, stand, dpos));
                    }
                }
            }
        }
    }

    if let Some((dist, stand, door)) = tier1_unlocked_entrance {
        tracing::info!(
            "intimacy/bootycall: interior entry resolved via unlocked entrance door (int={player_int}, dist={dist:.1}m, pos=({:.2},{:.2},{:.2}))",
            stand.x, stand.y, stand.z
        );
        return Some((stand, Some(door)));
    }
    if let Some((dist, stand, door)) = tier2_locked_entrance {
        tracing::info!(
            "intimacy/bootycall: interior entry resolved via elevator/front foyer door (int={player_int}, dist={dist:.1}m, pos=({:.2},{:.2},{:.2}))",
            stand.x, stand.y, stand.z
        );
        return Some((stand, Some(door)));
    }
    if let Some((dist, stand, door)) = tier3_unlocked_interior {
        tracing::info!(
            "intimacy/bootycall: interior entry resolved via same-floor interior door (int={player_int}, dist={dist:.1}m, pos=({:.2},{:.2},{:.2}))",
            stand.x, stand.y, stand.z
        );
        return Some((stand, Some(door)));
    }

    // Tier 4: No pooled doors matched — scan 16 radial directions inside the same CInteriorProxy
    // and pick the farthest verified solid floor with clear headroom.
    let mut best_ring: Option<(f32, Vec3)> = None;
    for &radius in &[10.0f32, 8.0, 6.0, 4.5, 3.2, 2.4] {
        for k in 0..16 {
            let ang = (k as f32) * (std::f32::consts::TAU / 16.0);
            let cx = ppos.x + ang.cos() * radius;
            let cy = ppos.y + ang.sin() * radius;
            if get_interior_at_coords(Vec3::new(cx, cy, ppos.z)) != player_int {
                continue;
            }
            let Some(stand) = probe_floor_stand_pos(cx, cy, ppos.z) else {
                continue;
            };
            if get_interior_at_coords(stand) != player_int {
                continue;
            }
            let dist = stand.dist_2d(ppos);
            if dist >= 2.2 && best_ring.map_or(true, |(best_d, _)| dist > best_d) {
                best_ring = Some((dist, stand));
            }
        }
        if best_ring.is_some() {
            break;
        }
    }
    if let Some((dist, stand)) = best_ring {
        tracing::info!(
            "intimacy/bootycall: interior entry resolved via same-CInteriorProxy foyer ring (int={player_int}, dist={dist:.1}m, pos=({:.2},{:.2},{:.2}))",
            stand.x, stand.y, stand.z
        );
        return Some((stand, Some(stand)));
    }
    None
}

/// Live-engine Mode B spawn resolver:
/// - Preserves Jason's Key Lento Safehouse outdoor stairs walk-up unchanged.
/// - Inside any other safehouse interior (`player_int > 0`, including multi-floor apartments, Y Hotel
///   2F Suite, and Billionaire Penthouse), resolves a verified same-floor doorway/foyer spawn point.
/// - Outdoors near any other safehouse, picks the ground-level walk-up point and snaps Z to ground.
fn resolve_mode_b_spawn_live(ppos: Vec3) -> (Vec3, Option<Vec3>) {
    if is_near_key_lento_crib(ppos) {
        return (choose_mode_b_spawn(ppos), None);
    }
    let player_int = get_interior_at_coords(ppos);
    if player_int > 0 {
        if let Some(res) = resolve_interior_entry_point(ppos, player_int) {
            return res;
        }
        tracing::warn!(
            "intimacy/bootycall: inside safehouse interior {player_int} at ({:.2},{:.2},{:.2}) but no same-floor doorway/foyer resolved — falling back to zone spawn",
            ppos.x, ppos.y, ppos.z
        );
    }
    let fallback = choose_mode_b_spawn(ppos);
    let snapped = probe_floor_stand_pos(fallback.x, fallback.y, fallback.z).unwrap_or(fallback);
    (snapped, None)
}

/// Pure helper deciding whether Mode A (`PickupAtMandyHouse`) should defer streaming/spawning
/// until Jason approaches within `PICKUP_SPAWN_RADIUS_M` (120 m) of `pickup_pos` so world
/// collision and streaming are loaded around the pickup spot.
pub fn should_defer_pickup_spawn_for(mode: SpawnMode, player_pos: Vec3, pickup_pos: Vec3) -> bool {
    mode == SpawnMode::PickupAtMandyHouse && player_pos.dist_2d(pickup_pos) > PICKUP_SPAWN_RADIUS_M
}

/// Pure helper deciding whether Mode A (`PickupAtMandyHouse`) should defer streaming/spawning
/// `cs_mandy` until Jason approaches within `PICKUP_SPAWN_RADIUS_M` (120 m) of her house.
#[cfg(test)]
pub fn should_defer_pickup_spawn(mode: SpawnMode, player_pos: Vec3) -> bool {
    should_defer_pickup_spawn_for(mode, player_pos, MANDY_HOUSE_PICKUP_POS)
}

/// Pure helper deciding whether native bottom-right crib interaction prompts should be visible
/// when `at_safehouse` has already been evaluated (e.g. via `is_in_any_safehouse_live`).
pub fn should_show_crib_prompts_at(
    at_safehouse: bool,
    player_pos: Vec3,
    mandy_pos: Vec3,
    player_in_veh: bool,
    mandy_in_veh: bool,
    phone_open: bool,
    modal_open: bool,
    scene_active: bool,
) -> bool {
    !player_in_veh
        && !mandy_in_veh
        && !phone_open
        && !modal_open
        && !scene_active
        && at_safehouse
        && player_pos.dist(mandy_pos) <= CRIB_PROMPT_DIST_M
}

/// Pure helper deciding whether native bottom-right crib interaction prompts should be visible.
#[cfg(test)]
pub fn should_show_crib_prompts(
    player_pos: Vec3,
    mandy_pos: Vec3,
    player_in_veh: bool,
    mandy_in_veh: bool,
    phone_open: bool,
    modal_open: bool,
    scene_active: bool,
) -> bool {
    should_show_crib_prompts_at(
        is_in_any_safehouse(player_pos),
        player_pos,
        mandy_pos,
        player_in_veh,
        mandy_in_veh,
        phone_open,
        modal_open,
        scene_active,
    )
}

// ============================================================================
// Runtime State Machine (Synchronized Between Frame Tick & Script Thread)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    /// Mode A when Jason is > 120 m from Mandy's house: native blip + GPS route are active immediately,
    /// while `cs_mandy` streaming/spawning waits until Jason drives within `PICKUP_SPAWN_RADIUS_M`.
    ApproachingPickup {
        blip_id: i32,
        started_ms: u64,
    },
    StreamingModel {
        mode: SpawnMode,
        spawn_pos: Vec3,
        /// Existing pickup blip carried over from `ApproachingPickup`, or `0` to create on spawn.
        blip_id: i32,
        started_ms: u64,
        /// Resolved 12-byte Pipework look descriptor (`0x181B_1544`) once `cs_mandy` model_idx is ready.
        look_checked: bool,
        pipework_look: Option<[u8; 12]>,
        look_wait_start_ms: u64,
    },
    PickupWait {
        mandy: usize,
        mandy_handle: u32,
        blip_id: i32,
        started_ms: u64,
        last_blip_ms: u64,
    },
    Following {
        mandy: usize,
        mandy_handle: u32,
        blip_id: i32,
        crib_blip_id: i32,
        group: Option<GroupId16>,
        last_blip_ms: u64,
        last_log_ms: u64,
    },
    InScene {
        mandy: usize,
        mandy_handle: u32,
        blip_id: i32,
        crib_blip_id: i32,
        group: Option<GroupId16>,
    },
    Dismissing {
        mandy: usize,
        mandy_handle: u32,
        started_ms: u64,
        /// Optional navmesh waypoint (e.g. driveway road or apartment doorway) during walk-out.
        nav_target: Option<Vec3>,
        /// When true (multi-floor/interior apartment dismissal), cleanly despawn upon reaching `nav_target`
        /// instead of switching to `TASK_WANDER_STANDARD` inside the apartment.
        despawn_at_target: bool,
        wandering: bool,
        last_task_ms: u64,
    },
}

impl Phase {
    fn tracked_mandy(&self) -> Option<(usize, u32)> {
        match *self {
            Phase::PickupWait { mandy, mandy_handle, .. }
            | Phase::Following { mandy, mandy_handle, .. }
            | Phase::InScene { mandy, mandy_handle, .. }
            | Phase::Dismissing { mandy, mandy_handle, .. } => Some((mandy, mandy_handle)),
            Phase::Idle | Phase::ApproachingPickup { .. } | Phase::StreamingModel { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingCashVerify {
    companion_name: &'static str,
    deducted_usd: i64,
    op_id: u32,
    before: crate::rva::LiveCashSnapshot,
    verify_at_ms: u64,
}

#[derive(Clone, Copy, Debug)]
struct PendingClientCredit {
    amount_usd: u32,
    toast_title: &'static str,
    client_name: &'static str,
    is_tip: bool,
}

#[derive(Clone, Copy, Debug)]
struct PendingClientCashVerify {
    client_name: &'static str,
    added_usd: u32,
    op_id: u32,
    before: crate::rva::LiveCashSnapshot,
    verify_at_ms: u64,
}

struct BootycallState {
    focused: bool,
    look_response: Option<crate::undress::GuestLook>,
    phase: Phase,
    owner_protagonist: ActiveProtagonist,
    active_spec: CompanionSpec,
    pending_spec: Option<CompanionSpec>,
    pending_start: bool,
    pending_adopt: Option<(usize, &'static str, bool)>,
    adopted_world_ped: bool,
    pending_dismiss: bool,
    pending_abort: bool,
    pending_enter_scene: bool,
    pending_exit_scene: bool,
    paid: bool,
    /// Paying incall client payout guards (base rate paid once; optional $250 VIP upsell paid once).
    client_paid_base: bool,
    client_paid_upsell: bool,
    /// Set when an apartment lap dance upgrades directly into a VISF VIP Happy Ending so the
    /// scene completion credits `rate_usd + 250` (if base unpaid) or `+250` (if base already paid).
    client_upsell_scene_pending: bool,
    /// Queued real Green Wallet credits (`CInventory::AddItemAutoResolve`) from paying incall clients.
    pending_client_credits: Vec<PendingClientCredit>,
    pending_client_cash_verify: Option<PendingClientCashVerify>,
    /// Saved Couch/Chair furniture target while the native 3-choice Incall Couch modal is open.
    pending_incall_couch_target: Option<crate::furniture::FurnitureTarget>,
    /// Queued script-thread CPedGroup rejoin after an apartment pole show or couch lap dance finishes.
    pending_rejoin_after_apt_activity: bool,
    pending_cash_verify: Option<PendingCashVerify>,
    model_req: Option<Box<PinnedPedModelReq>>,
    /// Cached entrance doorway coordinate when the companion entered an interior apartment/suite,
    /// used for clean doorway walk-out on `"Send Home"`.
    apt_exit_door: Option<Vec3>,
    /// Tracks interior Mode B spawn `(spawn_pos, spawned_ms)` so if a companion gets pinned behind a
    /// locked door or furniture for >= 4.5s without moving, we auto-rescue them to an open same-room spot.
    interior_spawn_guard: Option<(Vec3, u64)>,
    /// Timestamp (ms) when a following companion first became stranded on another floor/outside
    /// while the player is inside a multi-floor safehouse interior (`0` = not mismatched).
    floor_mismatch_since_ms: u64,
    /// Periodic on-foot position snapshot used to detect and cancel stray panic/flee AI
    /// (`CTaskSmartFlee`) if a companion starts bolting away from the player (even if chased).
    flee_sample_ms: u64,
    flee_sample_ppos: Vec3,
    flee_sample_mpos: Vec3,
    flee_sample_dist: f32,
    last_flee_recover_ms: u64,
    /// Original `CRelationshipGroup` hash of each recruited companion `(ped, handle, orig_rel_hash)`
    /// so dismissal and "Dismiss All Followers" cleanly restore ambient relationship & flags.
    recruited_history: Vec<(usize, u32, u32)>,
}

impl BootycallState {
    const fn new() -> Self {
        Self {
            focused: true,
            look_response: None,
            phase: Phase::Idle,
            owner_protagonist: ActiveProtagonist::Jason,
            active_spec: CompanionSpec::mandy(),
            pending_spec: None,
            pending_start: false,
            pending_adopt: None,
            adopted_world_ped: false,
            pending_dismiss: false,
            pending_abort: false,
            pending_enter_scene: false,
            pending_exit_scene: false,
            paid: false,
            client_paid_base: false,
            client_paid_upsell: false,
            client_upsell_scene_pending: false,
            pending_client_credits: Vec::new(),
            pending_client_cash_verify: None,
            pending_incall_couch_target: None,
            pending_rejoin_after_apt_activity: false,
            pending_cash_verify: None,
            model_req: None,
            apt_exit_door: None,
            interior_spawn_guard: None,
            floor_mismatch_since_ms: 0,
            flee_sample_ms: 0,
            flee_sample_ppos: Vec3::ZERO,
            flee_sample_mpos: Vec3::ZERO,
            flee_sample_dist: 0.0,
            last_flee_recover_ms: 0,
            recruited_history: Vec::new(),
        }
    }
}

/// Detects whether a companion ped is actively fleeing away from the player over a sample window,
/// even when the player chases after them. Returns `(fleeing, radial_away_m)`.
fn is_companion_fleeing_away(
    prev_ppos: Vec3,
    prev_mpos: Vec3,
    ppos: Vec3,
    mpos: Vec3,
    at_safehouse: bool,
) -> (bool, f32) {
    let dist = ppos.dist(mpos);
    let m_delta = mpos.sub(prev_mpos);
    let m_moved = m_delta.len_sq().sqrt();
    if m_moved < 1.5 {
        return (false, 0.0);
    }
    let sep = prev_mpos.sub(prev_ppos);
    let sep_len = sep.len_sq().sqrt();
    // If they started almost on top of the player, measure radial departure from `prev_ppos`.
    let away_comp = if sep_len >= 0.5 {
        (m_delta.x * sep.x + m_delta.y * sep.y + m_delta.z * sep.z) / sep_len
    } else {
        mpos.dist(prev_ppos) - sep_len
    };
    let fleeing = if at_safehouse {
        dist > 4.5 && away_comp >= 2.2
    } else {
        dist > 12.0 && away_comp >= 5.0
    };
    (fleeing, away_comp)
}

// Each accepted guest owns the complete original streaming, follow, billing and
// dismissal lifecycle. Only the focused guest may write shared prompts and GPS.
struct Guests {
    current: BootycallState,
    others: Vec<BootycallState>,
}

impl std::ops::Deref for Guests {
    type Target = BootycallState;
    fn deref(&self) -> &Self::Target { &self.current }
}
impl std::ops::DerefMut for Guests {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.current }
}

impl BootycallState {
    fn has_tasks(&self) -> bool {
        !matches!(self.phase, Phase::Idle) || self.pending_start || self.pending_adopt.is_some()
            || self.pending_cash_verify.is_some() || self.pending_client_cash_verify.is_some()
            || !self.pending_client_credits.is_empty()
    }

    fn matches_invite(&self, spec: CompanionSpec) -> bool {
        let guest = if self.pending_start { self.pending_spec }
            else if !matches!(self.phase, Phase::Idle) { Some(self.active_spec) }
            else { None };
        guest.is_some_and(|g| g.model_key == spec.model_key &&
            (g.outfit_id == spec.outfit_id || matches!(g.model_key, JASON_MODEL_KEY | LUCIA_MODEL_KEY | MANDY_MODEL_KEY)))
    }
}

impl Guests {
    const fn new() -> Self {
        Self { current: BootycallState::new(), others: Vec::new() }
    }

    fn accept(&mut self, spec: CompanionSpec) -> bool {
        if self.matches_invite(spec) || self.others.iter().any(|g| g.matches_invite(spec)) {
            return false;
        }
        if self.has_tasks() {
            let mut previous = std::mem::replace(&mut self.current, BootycallState::new());
            previous.focused = false;
            self.others.push(previous);
        }
        self.current.pending_spec = Some(spec);
        self.current.pending_start = true;
        true
    }

    fn promote(&mut self) {
        self.others.retain(BootycallState::has_tasks);
        if !matches!(self.phase, Phase::Idle | Phase::Dismissing { .. }) || self.pending_start {
            return;
        }
        if let Some(i) = self.others.iter().rposition(|g| !matches!(g.phase, Phase::Idle | Phase::Dismissing { .. }) || g.pending_start) {
            let mut next = self.others.remove(i);
            next.focused = true;
            let mut previous = std::mem::replace(&mut self.current, next);
            if previous.has_tasks() {
                previous.focused = false;
                self.others.push(previous);
            }
        }
    }
}

static STATE: Mutex<Guests> = Mutex::new(Guests::new());
static HAS_SCRIPT_WORK: AtomicBool = AtomicBool::new(false);
static SAFEHOUSE_INTERACTIONS: AtomicBool = AtomicBool::new(true);
static PARTNER_PROMPTS: AtomicBool = AtomicBool::new(true);
static CRIB_PROMPTS_VISIBLE: AtomicBool = AtomicBool::new(false);
static DISMISS_PROMPT_VISIBLE: AtomicBool = AtomicBool::new(false);
static FURNITURE_PROMPT_VISIBLE: AtomicBool = AtomicBool::new(false);
static ACTIVE_MANDY_PED: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_MANDY_HANDLE: AtomicU32 = AtomicU32::new(0);
static ACTIVE_MODEL_KEY: AtomicU64 = AtomicU64::new(MANDY_MODEL_KEY);
static ACTIVE_PAYING_CLIENT: AtomicBool = AtomicBool::new(false);
static IN_BOOTYCALL_SCENE: AtomicBool = AtomicBool::new(false);
static DISMISS_ALL_PENDING: AtomicBool = AtomicBool::new(false);
static LAST_PUMP_MS: AtomicU64 = AtomicU64::new(0);
/// Direct in-person live partner protagonist (`Lucia` when playing Jason, `Jason` when playing Lucia)
/// detected nearby in free-roam (`Phase::Idle`) so Jason & Lucia can initiate sex directly without a phone call.
static LIVE_PARTNER_PED: AtomicUsize = AtomicUsize::new(0);
static LIVE_PARTNER_IS_MALE: AtomicBool = AtomicBool::new(false);
static LAST_PARTNER_SCAN_MS: AtomicU64 = AtomicU64::new(0);
const LIVE_PARTNER_PROMPT_DIST_M: f32 = 5.0;
/// Last valid player `CPedGroup` handle resolved via `GET_PED_GROUP_INDEX` this session.
/// After a dismissed companion empties the group, the native can start returning an all-zero
/// handle even though the permanent `PLAYER_GROUP` itself stays valid, so reuse the cached handle.
static CACHED_PLAYER_GROUP_LO: AtomicU64 = AtomicU64::new(0);
static CACHED_PLAYER_GROUP_HI: AtomicU64 = AtomicU64::new(0);

/// Verifies that `ped` is STILL the exact companion instance we spawned (same generation-stamped
/// entity handle `[ped + 0x9C]`, same `mm64` model key, live in `CPedPool`, NEVER `s_LocalPlayerPed`).
#[inline]
fn is_tracked_companion(ped: usize, handle: u32, model_key: u64) -> bool {
    if ped == 0 || handle == 0 || local_player_ped() == Some(ped) {
        return false;
    }
    is_ped_live(ped) && entity_handle(ped) == Some(handle) && is_ped_model(ped, model_key)
}

pub fn partner_prompts_enabled() -> bool {
    PARTNER_PROMPTS.load(Ordering::Acquire)
}

pub fn set_partner_prompts_enabled(on: bool) {
    if PARTNER_PROMPTS.swap(on, Ordering::AcqRel) != on {
        // Clearing native UI belongs on the script thread. Keep partner discovery
        // available to explicit manual actions, even while prompts are hidden.
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
        tracing::info!("intimacy: Jason & Lucia prompts -> {on}");
    }
}

// None denotes the nearby protagonist in free roam. A WhatUp invitation can
// also have either protagonist as its target. All other dates keep their UI.
fn allow_partner_actions(on: bool, invited: Option<u64>) -> bool {
    on || invited.is_some_and(|key| !matches!(key, JASON_MODEL_KEY | LUCIA_MODEL_KEY))
}

fn current_actions_allowed() -> bool {
    let invited = (ACTIVE_MANDY_PED.load(Ordering::Acquire) != 0)
        .then(|| ACTIVE_MODEL_KEY.load(Ordering::Acquire));
    allow_partner_actions(partner_prompts_enabled(), invited)
}

fn clear_partner_visibility() -> bool {
    // Every swap must run, even if the first slot was visible.
    let standing = CRIB_PROMPTS_VISIBLE.swap(false, Ordering::AcqRel);
    let dismiss = DISMISS_PROMPT_VISIBLE.swap(false, Ordering::AcqRel);
    let context = FURNITURE_PROMPT_VISIBLE.swap(false, Ordering::AcqRel);
    standing || dismiss || context
}

#[inline]
pub fn safehouse_interactions_enabled() -> bool {
    SAFEHOUSE_INTERACTIONS.load(Ordering::Relaxed)
}

/// Enables or disables contextual furniture prompts inside apartments & safehouses (bed, couch,
/// chair, table, counter, and indoor wall). When turned off, wakes the script thread so any active
/// furniture prompt immediately reverts to `Spend Time` / native bed & couch prompts without
/// affecting `Spend Time`, `Send Home`, outdoor/car prompts, or F7/F8.
pub fn set_safehouse_interactions_enabled(on: bool) {
    let prev = SAFEHOUSE_INTERACTIONS.swap(on, Ordering::Relaxed);
    if prev != on {
        if !on {
            crate::furniture::clear_pending_scene();
            crate::furniture::clear_active_target();
        }
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
        tracing::info!("intimacy/bootycall: apartment/safehouse furniture prompts -> {on}");
    }
}

/// Pure gating helper: returns `true` when contextual apartment/safehouse furniture & indoor wall
/// prompts (`Bed`, `Couch`, `Chair`, `Table`, `Counter`, safehouse `Wall`) are allowed.
#[inline]
pub(crate) fn should_allow_safehouse_furniture(at_safehouse: bool, setting_enabled: bool) -> bool {
    !at_safehouse || setting_enabled
}

#[inline]
pub fn has_script_work() -> bool {
    HAS_SCRIPT_WORK.load(Ordering::Acquire) || DISMISS_ALL_PENDING.load(Ordering::Acquire)
}

#[inline]
pub fn in_companion_scene() -> bool {
    IN_BOOTYCALL_SCENE.load(Ordering::Acquire)
}

pub fn is_dismiss_all_pending() -> bool {
    DISMISS_ALL_PENDING.load(Ordering::Acquire)
}

/// Queues a full script-thread sweep that dismisses the active companion AND removes every
/// non-story NPC follower from the player's `CPedGroup` (exposed in Mod Settings -> Intimacy).
pub fn request_dismiss_all_followers() {
    crate::phone::clear_accepted_invites();
    crate::flirt::request_abort("dismiss all followers");
    DISMISS_ALL_PENDING.store(true, Ordering::Release);
    HAS_SCRIPT_WORK.store(true, Ordering::Release);
    tracing::info!("intimacy/bootycall: queued 'Dismiss All Followers' sweep");
}

/// Returns `true` iff `(ped, handle)` is currently walking off in `Phase::Dismissing`.
pub fn is_dismissing_ped(ped: usize, handle: u32) -> bool {
    if ped == 0 || handle == 0 {
        return false;
    }
    STATE
        .try_lock()
        .ok()
        .is_some_and(|st| std::iter::once(&st.current).chain(&st.others).any(|g|
            matches!(g.phase, Phase::Dismissing { mandy, mandy_handle, .. } if mandy == ped && mandy_handle == handle)))
}

#[inline]
pub fn crib_prompts_visible() -> bool {
    (current_actions_allowed() && CRIB_PROMPTS_VISIBLE.load(Ordering::Acquire))
        || DISMISS_PROMPT_VISIBLE.load(Ordering::Acquire)
}

#[inline]
pub fn furniture_prompt_visible() -> bool {
    current_actions_allowed() && FURNITURE_PROMPT_VISIBLE.load(Ordering::Acquire)
}

/// Lock-free check for whether the currently active companion is a paying Lucia incall client.
#[inline]
pub fn is_paying_client_active_fast() -> bool {
    ACTIVE_PAYING_CLIENT.load(Ordering::Acquire) && ACTIVE_MANDY_PED.load(Ordering::Acquire) != 0
}

/// Returns `(client_ped, display_name, rate_usd, request_kind, paid_base)` when a live paying
/// incall client is currently active with Lucia.
pub fn active_paying_client() -> Option<(usize, &'static str, u32, crate::fappages::ClientRequestKind, bool)> {
    let ped = active_companion_ped()?;
    if !ACTIVE_PAYING_CLIENT.load(Ordering::Acquire) {
        return None;
    }
    let st = STATE.lock().ok()?;
    if !st.active_spec.is_paying_client {
        return None;
    }
    let req = st
        .active_spec
        .client_request_kind
        .unwrap_or(crate::fappages::ClientRequestKind::FullVip);
    Some((ped, st.active_spec.display_name, st.active_spec.rate_usd, req, st.client_paid_base))
}

/// Pure helper computing how much a paying incall client owes on completion of a VISF scene:
/// - `upsell_from_lap == true` & `!paid_base`: base `rate_usd + 250` (marks both base & upsell paid)
/// - `upsell_from_lap == true` & `paid_base && !paid_upsell`: `250` (marks upsell paid)
/// - `upsell_from_lap == false` & `!paid_base`: base `rate_usd` (marks base paid)
/// - `upsell_from_lap == false` & `paid_base && !paid_upsell`: `250` (marks upsell paid)
/// - Already paid both -> `(0, false, false)` (zero double-payouts).
pub(crate) fn compute_paying_client_visf_payout(
    rate_usd: u32,
    paid_base: bool,
    paid_upsell: bool,
    upsell_from_lap: bool,
) -> (u32, bool, bool) {
    const UPSELL_USD: u32 = 250;
    if !paid_base {
        if upsell_from_lap {
            (rate_usd.saturating_add(UPSELL_USD), true, true)
        } else {
            (rate_usd, true, false)
        }
    } else if !paid_upsell {
        (UPSELL_USD, false, true)
    } else {
        (0, false, false)
    }
}

/// Queues a real persisted Green Wallet cash credit from the active paying incall client.
/// Guards `mark_base_paid` and `mark_upsell_paid` inside `STATE` so double-payouts cannot occur.
pub fn credit_paying_client_cash(
    amount_usd: u32,
    toast_title: &'static str,
    is_tip: bool,
    mark_base_paid: bool,
    mark_upsell_paid: bool,
) -> bool {
    if amount_usd == 0 {
        return false;
    }
    let Ok(mut st) = STATE.lock() else {
        return false;
    };
    if !st.active_spec.is_paying_client {
        return false;
    }
    if mark_base_paid {
        if st.client_paid_base {
            return false;
        }
        st.client_paid_base = true;
    }
    if mark_upsell_paid {
        if st.client_paid_upsell {
            return false;
        }
        st.client_paid_upsell = true;
    }
    let client_name = st.active_spec.display_name;
    st.pending_client_credits.push(PendingClientCredit {
        amount_usd,
        toast_title,
        client_name,
        is_tip,
    });
    HAS_SCRIPT_WORK.store(true, Ordering::Release);
    true
}

/// Marks the upcoming VISF scene as a VIP Happy Ending upsell directly from an apartment lap dance.
pub fn mark_apt_lap_upsell_scene_pending() {
    if let Ok(mut st) = STATE.lock() {
        if st.active_spec.is_paying_client {
            st.client_upsell_scene_pending = true;
        }
    }
}

/// Requests that the active paying client rejoin Lucia's `CPedGroup` cleanly after an apartment
/// pole show or couch lap dance finishes.
pub fn request_rejoin_paying_client_group() {
    if let Ok(mut st) = STATE.lock() {
        if st.active_spec.is_paying_client && matches!(st.phase, Phase::Following { .. }) {
            st.pending_rejoin_after_apt_activity = true;
            HAS_SCRIPT_WORK.store(true, Ordering::Release);
        }
    }
}

#[inline]
pub fn active_companion_ped() -> Option<usize> {
    let p = ACTIVE_MANDY_PED.load(Ordering::Acquire);
    let h = ACTIVE_MANDY_HANDLE.load(Ordering::Acquire);
    let key = ACTIVE_MODEL_KEY.load(Ordering::Acquire);
    is_tracked_companion(p, h, key).then_some(p)
}

#[allow(dead_code)]
#[inline]
pub fn active_mandy_ped() -> Option<usize> {
    active_companion_ped()
}

pub fn is_female_guest(ped: usize) -> bool {
    STATE.lock().is_ok_and(|st| !st.active_spec.is_male() &&
        st.phase.tracked_mandy().is_some_and(|(p, h)| p == ped && is_tracked_companion(p, h, st.active_spec.model_key)))
}

/// Returns the currently live world partner protagonist ped (`Lucia` when playing Jason,
/// `Jason` when playing Lucia) if standing nearby or sharing a vehicle in free-roam (`Phase::Idle`).
pub fn live_partner_protag_ped() -> Option<usize> {
    let ped = LIVE_PARTNER_PED.load(Ordering::Acquire);
    (ped != 0 && is_ped_live(ped) && !is_ped_dead_or_dying(ped)).then_some(ped)
}

/// Returns the active VISF scene partner ped — prioritizing any active WhatUp!/Pester/Fappages/Flirt
/// companion first, then any nearby live partner protagonist (`Lucia` / `Jason`).
pub fn active_scene_partner_ped() -> Option<usize> {
    active_companion_ped().or_else(live_partner_protag_ped)
}

pub(crate) fn choice_identity(ped: usize) -> Option<crate::choice::Target> {
    if !is_ped_live(ped) || crate::rva::is_ped_dead_or_dying(ped) || local_player_ped()==Some(ped) {
        return None;
    }
    let handle = entity_handle(ped)?;
    let info = if active_companion_ped()==Some(ped) {
        let st = STATE.lock().ok()?;
        if ACTIVE_MANDY_HANDLE.load(Ordering::Acquire)!=handle { return None; }
        (st.active_spec.display_name,st.active_spec.is_male())
    } else if live_partner_protag_ped()==Some(ped) {
        if crate::rva::is_lucia_ped(ped) { ("Lucia",false) }
        else if crate::rva::is_jason_ped(ped) { ("Jason",true) }
        else { return None; }
    } else {
        return None;
    };
    crate::choice::Target::identify(handle,crate::rva::is_mandy_ped(ped),Some(info))
}

/// Returns the display name of the currently active companion or nearby partner protagonist (or `"Partner"`).
pub fn active_companion_name() -> &'static str {
    if active_companion_ped().is_some() {
        if let Ok(st) = STATE.lock() {
            return st.active_spec.display_name;
        }
    }
    if LIVE_PARTNER_PED.load(Ordering::Acquire) != 0 {
        return if LIVE_PARTNER_IS_MALE.load(Ordering::Acquire) { "Jason" } else { "Lucia" };
    }
    "Partner"
}

/// Queues summoning any companion (`CompanionSpec::mandy()` or a Fappages stripper).
pub fn request_start_companion(spec: CompanionSpec) {
    if let Ok(mut st) = STATE.lock() {
        if !st.accept(spec) {
            tracing::info!("intimacy: already invited '{}'", spec.display_name);
            return;
        }
        ACTIVE_MANDY_PED.store(0, Ordering::Release);
        ACTIVE_MANDY_HANDLE.store(0, Ordering::Release);
        ACTIVE_PAYING_CLIENT.store(false, Ordering::Release);
        clear_partner_visibility();
        crate::furniture::clear_active_target();
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
        tracing::info!(
            "intimacy/bootycall: queued companion '{}' (model={:#018x}, pickup={})",
            spec.display_name,
            spec.model_key,
            spec.pickup_area_name
        );
    }
}

/// Adopts an ALREADY-LIVE world ped (a woman Jason or a man Lucia successfully flirted with inside a
/// Vice City club or on the street) straight into VISF's native companion follow / car-ride /
/// 15-safehouse / intimacy pipeline without respawning them.
pub fn request_adopt_live_companion(ped: usize, display_name: &'static str, is_club: bool) {
    if ped == 0 {
        return;
    }
    if let Ok(mut st) = STATE.lock() {
        if st.has_tasks() || !st.others.is_empty() { return; }
        st.pending_adopt = Some((ped, display_name, is_club));
        st.pending_abort = false;
        st.pending_dismiss = false;
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
        tracing::info!(
            "intimacy/bootycall: queued live world companion adoption '{display_name}' (ped={ped:#x}, is_club={is_club})"
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestId {
    pub ped: usize,
    handle: u32,
    key: u64,
    pub male: bool,
    pub name: &'static str,
}

impl GuestId {
    pub(crate) fn matches_dialog(self, ped: usize, target: crate::choice::Target) -> bool {
        self.ped == ped && target.matches(self.handle, false)
    }

    pub fn live(self) -> bool {
        is_tracked_companion(self.ped, self.handle, self.key) && !is_ped_dead_or_dying(self.ped)
    }

    fn ready(st: &BootycallState, player: Vec3) -> Option<Self> {
        let Phase::Following { mandy, mandy_handle, .. } = st.phase else { return None };
        let g = Self {
            ped: mandy, handle: mandy_handle, key: st.active_spec.model_key,
            male: st.active_spec.is_male(), name: st.active_spec.display_name,
        };
        if st.pending_dismiss || st.pending_abort || st.pending_exit_scene || !g.live()
            || ped_current_vehicle(mandy).is_some() || entity_world_pos(mandy)?.dist(player) > CRIB_PROMPT_DIST_M {
            return None;
        }
        Some(g)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneGuests {
    pub first: GuestId,
    pub second: GuestId,
    pub anchor: &'static str,
    pub player: usize,
    handle: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestStart {
    Bed,
    SpendTime,
    Quick { keep_outfit: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestAction {
    Cancel,
    PairMenu,
    Start { trio: bool, keep_outfit: bool },
}

impl GuestStart {
    pub fn action(self, choice: crate::native_ui::KitchenChoice) -> GuestAction {
        use crate::native_ui::KitchenChoice;
        // The native feed reports confirm, option and back using the original
        // two outfit buttons. Only the Invited Guests modal maps them this way.
        match (self, choice) {
            (_, KitchenChoice::Decline) => GuestAction::Cancel,
            (Self::Quick { keep_outfit }, KitchenChoice::Bikini) =>
                GuestAction::Start { trio: false, keep_outfit },
            (_, KitchenChoice::Bikini) => GuestAction::PairMenu,
            (_, KitchenChoice::Nude) => GuestAction::Start {
                trio: true, keep_outfit: matches!(self, Self::Quick { keep_outfit: true }),
            },
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GuestSelection {
    pub guests: SceneGuests,
    pub start: GuestStart,
}

static GUEST_CHOICE: Mutex<Option<GuestSelection>> = Mutex::new(None);

fn trio_anchor(female_player: bool, first_male: bool, second_male: bool) -> Option<&'static str> {
    match (female_player, first_male, second_male) {
        (false, false, false) => Some("trio_mff"),
        (true, true, true) => Some("trio_mmf"),
        (true, false, false) => Some("trio_fff"),
        _ => None,
    }
}

impl SceneGuests {
    pub fn live(self) -> bool {
        local_player_ped() == Some(self.player) && entity_handle(self.player) == Some(self.handle)
            && !is_ped_dead_or_dying(self.player) && !is_on_mission()
            && self.first.live() && self.second.live()
    }
    pub fn pair_ready(self) -> bool {
        if local_player_ped() != Some(self.player) || entity_handle(self.player) != Some(self.handle)
            || is_ped_dead_or_dying(self.player) || is_on_mission() || is_dismiss_all_pending()
            || ped_current_vehicle(self.player).is_some() {
            return false;
        }
        let Some(pos) = entity_world_pos(self.player) else { return false };
        STATE.lock().is_ok_and(|st| GuestId::ready(&st, pos) == Some(self.first))
    }

    pub fn current() -> Option<Self> {
        let player = local_player_ped()?;
        if !is_ped_live(player) || is_on_mission() || is_ped_dead_or_dying(player)
            || ped_current_vehicle(player).is_some() || is_dismiss_all_pending() {
            return None;
        }
        let pos = entity_world_pos(player)?;
        let female = active_protagonist()? == ActiveProtagonist::Lucia;
        let st = STATE.lock().ok()?;
        Self::from_followers(player, pos, female, &st.current, &st.others)
    }

    // The script pump already owns STATE. Use the same selection rules there
    // and at confirmation without taking the roster lock recursively.
    fn from_followers(
        player: usize, pos: Vec3, female: bool, focused: &BootycallState, others: &[BootycallState],
    ) -> Option<Self> {
        let first = GuestId::ready(focused, pos)?;
        others.iter().rev().find_map(|guest| {
            let second = GuestId::ready(guest, pos)?;
            let anchor = trio_anchor(female, first.male, second.male)?;
            if first.ped == second.ped || first.handle == second.handle { return None; }
            Some(Self { first, second, anchor, player, handle: entity_handle(player)? })
        })
    }
}

pub fn open_guest_selection(start: GuestStart) -> bool {
    let Some(guests) = SceneGuests::current() else { return false };
    // Two ready guests own this input. Never run the one-guest shortcut if
    // the chooser is busy. Missing packs are reported on Trio confirmation.
    let Ok(mut slot) = GUEST_CHOICE.lock() else { return true };
    if !crate::native_ui::open_guest_choice(guests.first.name, guests.second.name) { return true; }
    if start != GuestStart::Bed { crate::furniture::clear_pending_scene(); }
    *slot = Some(GuestSelection { guests, start });
    true
}

pub fn take_guest_selection() -> Option<GuestSelection> {
    let chosen = GUEST_CHOICE.lock().ok()?.take()?;
    (Some(chosen.guests) == SceneGuests::current()).then_some(chosen)
}

/// Called from `lib.rs::start_scene` when launching a crib hangout scene with the active companion.
pub fn on_scene_started(trio: Option<SceneGuests>) {
    IN_BOOTYCALL_SCENE.store(true, Ordering::Release);
    CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
    DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
    FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
    crate::furniture::clear_active_target();
    if let Ok(mut st) = STATE.lock() {
        st.pending_enter_scene = true;
        if let Some(selection) = trio {
            for guest in &mut st.others {
                if guest.phase.tracked_mandy() == Some((selection.second.ped, selection.second.handle)) {
                    guest.pending_enter_scene = true;
                }
            }
        }
    }
    HAS_SCRIPT_WORK.store(true, Ordering::Release);
}

/// Called from `lib.rs::stop_scene` when a bootycall / Fappages crib scene finishes.
pub fn on_scene_stopped(completed_normally: bool) {
    if !IN_BOOTYCALL_SCENE.swap(false, Ordering::AcqRel) {
        return;
    }
    let is_mandy = if let Ok(mut st) = STATE.lock() {
        let mut mandy = finish_guest(&mut st.current, completed_normally);
        for guest in &mut st.others {
            if guest.pending_enter_scene || matches!(guest.phase, Phase::InScene { .. }) {
                mandy |= finish_guest(guest, completed_normally);
            }
        }
        mandy
    } else {
        true
    };
    HAS_SCRIPT_WORK.store(true, Ordering::Release);
    if completed_normally {
        if is_mandy {
            crate::phone::on_hangout_completed();
        } else {
            crate::phone::on_escort_hangout_completed();
        }
    }
}

/// Called when the user disables the Intimacy mod or Mandy Bootycall toggle.
fn finish_guest(st: &mut BootycallState, completed_normally: bool) -> bool {
    st.pending_exit_scene = true;
    let upsell_pending = st.client_upsell_scene_pending;
    st.client_upsell_scene_pending = false;
    if completed_normally && st.active_spec.is_paying_client {
        let (amt, mark_base, mark_upsell) = compute_paying_client_visf_payout(
            st.active_spec.rate_usd,
            st.client_paid_base,
            st.client_paid_upsell,
            upsell_pending,
        );
        if amt > 0 {
            if mark_base {
                st.client_paid_base = true;
            }
            if mark_upsell {
                st.client_paid_upsell = true;
            }
            let title = if upsell_pending || (!mark_base && mark_upsell) {
                "VIP UPSELL PAYOUT"
            } else {
                "CLIENT PAYOUT"
            };
            let client_name = st.active_spec.display_name;
            st.pending_client_credits.push(PendingClientCredit {
                amount_usd: amt,
                toast_title: title,
                client_name,
                is_tip: false,
            });
            tracing::info!(
                "intimacy/bootycall: paying client '{}' completed VISF scene -> crediting +${amt} (title='{title}', paid_base={}, paid_upsell={})",
                st.active_spec.display_name,
                st.client_paid_base,
                st.client_paid_upsell
            );
        }
    }
    st.active_spec.is_mandy_bootycall
}

pub fn request_abort() {
    crate::phone::clear_accepted_invites();
    CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
    DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
    FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
    crate::furniture::clear_active_target();
    crate::furniture::clear_pending_scene();
    IN_BOOTYCALL_SCENE.store(false, Ordering::Release);
    if let Ok(mut st) = STATE.lock() {
        if st.has_tasks() || !st.others.is_empty() {
            st.pending_start = false;
            st.pending_abort = true;
            HAS_SCRIPT_WORK.store(true, Ordering::Release);
        }
    }
}

/// Frame-tick entry (called from `lib.rs::tick_frame`).
/// Consumes `phone::take_companion_invite_accepted()` and handles keyboard/controller activation of
/// the native bottom-right crib `CUiPrompt`s (`primary` = Spend Time, `secondary` = Send Home,
/// `furn_primary` / `furn_secondary` = context-specific Furniture / Public Wall / Car Sex prompts)
/// plus optional anytime `dismiss_hotkey` (for both Mandy and booked Fappages escorts).
pub fn tick_frame(
    primary_pressed: bool,
    secondary_pressed: bool,
    furn_primary: bool,
    furn_secondary: bool,
    dismiss_hotkey: bool,
) {
    if !crate::is_enabled() || !crate::phone::is_bootycall_enabled() {
        if HAS_SCRIPT_WORK.load(Ordering::Acquire) {
            request_abort();
        }
        return;
    }

    // 1. Consume completed WhatUp! bootycall invite from `phone.rs` (Mandy, Lucia, Story Males, Fappages, Pester)
    if !crate::is_scene_active() && !crate::native_ui::is_modal_open()
        && !crate::native_ui::has_unconsumed_choice()
        && !crate::strip_club::is_lap_dancing_fast() && !crate::escort::is_active_dance_or_solicit_fast()
        && !is_dismiss_all_pending()
    {
        if let Some(spec) = crate::phone::take_companion_invite_accepted() {
            request_start_companion(spec);
        }
    }

    // 1a. Consume native 3-choice Apartment Couch/Chair modal for Lucia's paying incall clients!
    if let Some(choice) = crate::native_ui::take_incall_couch_choice() {
        let target_and_client = STATE.lock().ok().and_then(|mut st| {
            let target = st.pending_incall_couch_target.take()?;
            if !st.active_spec.is_paying_client {
                return None;
            }
            Some((
                target,
                st.active_spec.display_name,
                st.active_spec.rate_usd,
                st.client_paid_base,
            ))
        });
        if let Some((target, name, rate_usd, paid_base)) = target_and_client {
            if let Some(cped) = active_companion_ped() {
                match choice {
                    crate::native_ui::KitchenChoice::Bikini => {
                        tracing::info!(
                            "intimacy/bootycall: Lucia chose Private Lap Dance for paying client '{name}' on {:?} (rate=${rate_usd}, paid_base={paid_base})",
                            target.kind
                        );
                        let _ = crate::strip_club::start_apartment_lap_dance(
                            cped,
                            name,
                            rate_usd,
                            paid_base,
                            target,
                        );
                    }
                    crate::native_ui::KitchenChoice::Nude => {
                        tracing::info!(
                            "intimacy/bootycall: Lucia chose Full VIP Session for paying client '{name}' on {:?} (rate=${rate_usd}, paid_base={paid_base})",
                            target.kind
                        );
                        let _ = crate::start_escort_scene(cped, 0, true, Some(target));
                    }
                    crate::native_ui::KitchenChoice::Decline => {
                        tracing::info!("intimacy/bootycall: Lucia declined incall couch modal for '{name}'");
                    }
                }
            }
        }
    }

    // 1b-incall. Consume native 3-choice Apartment Standing modal for Lucia's paying incall clients
    // (Private Twerk & Strip Show vs Full VIP VISF Session — works in ANY apartment/house with or without a pole!).
    if let Some(choice) = crate::native_ui::take_incall_standing_choice() {
        let client_info = STATE.lock().ok().and_then(|st| {
            if !st.active_spec.is_paying_client {
                return None;
            }
            Some((st.active_spec.display_name, st.active_spec.rate_usd, st.client_paid_base))
        });
        if let Some((name, rate_usd, paid_base)) = client_info {
            if let Some(cped) = active_companion_ped() {
                match choice {
                    crate::native_ui::KitchenChoice::Bikini => {
                        tracing::info!(
                            "intimacy/bootycall: Lucia chose Private Twerk & Strip Show for paying client '{name}' (rate=${rate_usd}, paid_base={paid_base})"
                        );
                        let _ = crate::escort::request_start_client_floor_dance();
                    }
                    crate::native_ui::KitchenChoice::Nude => {
                        tracing::info!(
                            "intimacy/bootycall: Lucia chose Standing Full VIP Session for paying client '{name}' (rate=${rate_usd}, paid_base={paid_base})"
                        );
                        let _ = crate::start_escort_scene(cped, 0, true, None);
                    }
                    crate::native_ui::KitchenChoice::Decline => {
                        tracing::info!("intimacy/bootycall: Lucia declined incall standing modal for '{name}'");
                    }
                }
            }
        }
    }

    // 1b. Direct in-person Jason <-> Lucia proximity scan while no WhatUp!/Pester/Flirt companion is active.
    let now_ms = crate::now_ms();
    if ACTIVE_MANDY_PED.load(Ordering::Acquire) == 0 {
        if now_ms.saturating_sub(LAST_PARTNER_SCAN_MS.load(Ordering::Relaxed)) >= 200 {
            LAST_PARTNER_SCAN_MS.store(now_ms, Ordering::Relaxed);
            let mut found_ped = 0usize;
            let mut found_is_male = false;
            let eligible = !crate::is_scene_active()
                && !is_on_mission()
                && !crate::escort::is_active_dance_or_solicit_fast()
                && !crate::escort::has_script_work();
            if eligible {
                if let Some(player) = local_player_ped().filter(|&p| is_ped_live(p) && !is_ped_dead_or_dying(p)) {
                    let player_is_jason = is_jason_ped(player);
                    let player_is_lucia = !player_is_jason && is_lucia_ped(player);
                    if player_is_jason || player_is_lucia {
                        if let Some(ppos) = entity_world_pos(player) {
                            let pveh = ped_current_vehicle(player);
                            let mut best_d = f32::MAX;
                            for_each_live_ped(player, |ped, tpos, _| {
                                if is_ped_dead_or_dying(ped) {
                                    return;
                                }
                                let is_partner = if player_is_jason {
                                    is_lucia_ped(ped)
                                } else {
                                    is_jason_ped(ped)
                                };
                                if !is_partner {
                                    return;
                                }
                                let tveh = ped_current_vehicle(ped);
                                let same_car = pveh.is_some() && pveh == tveh;
                                let d = ppos.dist(tpos);
                                let dz = (ppos.z - tpos.z).abs();
                                if (same_car
                                    || (pveh.is_none()
                                        && tveh.is_none()
                                        && d <= LIVE_PARTNER_PROMPT_DIST_M
                                        && dz <= 2.2))
                                    && d < best_d
                                {
                                    best_d = d;
                                    found_ped = ped;
                                    found_is_male = player_is_lucia;
                                }
                            });
                        }
                    }
                }
            }
            let prev = LIVE_PARTNER_PED.swap(found_ped, Ordering::AcqRel);
            LIVE_PARTNER_IS_MALE.store(found_is_male, Ordering::Release);
            if found_ped != 0 || prev != 0 {
                HAS_SCRIPT_WORK.store(true, Ordering::Release);
            }
            if found_ped != prev && found_ped != 0 {
                tracing::info!(
                    "intimacy/bootycall: detected live partner protagonist '{}' nearby (ped={found_ped:#x})",
                    if found_is_male { "Jason" } else { "Lucia" }
                );
            }
        }
    } else if LIVE_PARTNER_PED.swap(0, Ordering::AcqRel) != 0 {
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
    }

    let ui_free = !crate::is_scene_active()
        && !crate::native_ui::is_modal_open()
        && !crate::rva::is_cellphone_active();

    // 2a. Handle context-specific native furniture / public wall / car sex prompts
    if ui_free && furniture_prompt_visible() && (furn_primary || furn_secondary) {
        if let Some((prim, sec)) = crate::furniture::active_targets() {
            let chosen = if furn_primary { Some(prim) } else { sec };
            if let Some(target) = chosen {
                FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                // Paying incall client + Apartment Couch/Chair -> open native 3-choice Incall Couch modal
                // (Private Lap Dance vs Full VIP Session vs Not Now)!
                let incall_couch = matches!(
                    target.kind,
                    crate::furniture_catalog::FurnitureKind::Couch
                        | crate::furniture_catalog::FurnitureKind::Chair
                ) && ACTIVE_PAYING_CLIENT.load(Ordering::Acquire)
                    && ACTIVE_MANDY_PED.load(Ordering::Acquire) != 0;
                if incall_couch {
                    if let Ok(mut st) = STATE.lock() {
                        if st.active_spec.is_paying_client {
                            let name = st.active_spec.display_name;
                            let rate = st.active_spec.rate_usd;
                            let paid_base = st.client_paid_base;
                            st.pending_incall_couch_target = Some(target);
                            drop(st);
                            crate::furniture::clear_pending_scene();
                            crate::native_ui::open_incall_couch_modal(name, rate, paid_base, 250);
                            tracing::info!(
                                "intimacy/bootycall: player selected '{:?}' with paying client '{name}' -> opening Incall Couch modal (rate=${rate}, paid_base={paid_base})",
                                target.kind
                            );
                            return;
                        }
                    }
                }
                let Some(identity) = active_scene_partner_ped().and_then(choice_identity) else { return; };
                let name = identity.name;
                crate::furniture::arm_pending_scene(target);
                if target.kind == crate::furniture_catalog::FurnitureKind::Bed
                    && open_guest_selection(GuestStart::Bed)
                {
                    return;
                }
                crate::native_ui::open_companion_crib_choice_modal(identity);
                tracing::info!(
                    "intimacy/bootycall: player selected 'Use {} with {name}' (anchor_type='{}', key={:#018x}, anchor=({:.2},{:.2},{:.2}), yaw={:.2}) -> opening native modal",
                    target.kind.prompt_noun(),
                    target.kind.anchor_type(),
                    target.key64,
                    target.anchor_pos.x,
                    target.anchor_pos.y,
                    target.anchor_pos.z,
                    target.anchor_yaw,
                );
                return;
            }
        }
    }

    // 2b. Handle base native bottom-right crib prompts + outdoor/on-foot "Send Home" dismiss prompt
    if ui_free && (CRIB_PROMPTS_VISIBLE.load(Ordering::Acquire) || DISMISS_PROMPT_VISIBLE.load(Ordering::Acquire)) {
        if primary_pressed && current_actions_allowed() && CRIB_PROMPTS_VISIBLE.load(Ordering::Acquire) {
            CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
            DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
            crate::furniture::clear_pending_scene();
            if open_guest_selection(GuestStart::SpendTime) { return; }
            if let Some((_, name, rate, _, paid)) = active_paying_client() {
                crate::native_ui::open_incall_standing_modal(name, rate, paid, 250);
                return;
            }
            let Some(identity) = active_scene_partner_ped().and_then(choice_identity) else { return; };
            let name = identity.name;
            crate::native_ui::open_companion_crib_choice_modal(identity);
            tracing::info!("intimacy/bootycall: player selected 'Spend Time With {name}' -> opening native modal");
        } else if secondary_pressed && DISMISS_PROMPT_VISIBLE.load(Ordering::Acquire) {
            CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
            DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
            FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
            crate::furniture::clear_pending_scene();
            if let Ok(mut st) = STATE.lock() {
                st.pending_dismiss = true;
                HAS_SCRIPT_WORK.store(true, Ordering::Release);
                tracing::info!(
                    "intimacy/bootycall: player selected 'Send {} Home'",
                    st.active_spec.display_name
                );
            }
        }
    } else if ui_free && dismiss_hotkey && ACTIVE_MANDY_PED.load(Ordering::Acquire) != 0 {
        if let Ok(mut st) = STATE.lock() {
            if matches!(st.phase, Phase::Following { .. } | Phase::PickupWait { .. }) {
                CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                st.pending_dismiss = true;
                HAS_SCRIPT_WORK.store(true, Ordering::Release);
                tracing::info!(
                    "intimacy/bootycall: player pressed custom dismiss hotkey -> 'Send {} Home'",
                    st.active_spec.display_name
                );
            }
        }
    }
}

// ============================================================================
// Script-Thread Pump (Runs Exclusively Inside `undress::hook_unlock` Under `RVA_NATIVES_LOCK`)
// ============================================================================

unsafe fn create_companion_pickup_blip_locked(pos: Vec3, display_name: &str, focused: bool) -> i32 {
    let blip_id = unsafe {
        create_native_blip_at_coords_locked(pos, BLIP_STYLE_OBJECTIVE, BLIP_SPRITE_PARTNER, display_name)
    };
    if focused && blip_id != 0 {
        unsafe {
            add_native_blip_modifier_locked(blip_id, BLIP_MODIFIER_GPS_WAYPOINT);
            set_native_gps_blip_locked(blip_id);
            let _ = set_native_blip_route_locked(blip_id);
        }
    }
    blip_id
}

fn record_recruited_ped(history: &mut Vec<(usize, u32, u32)>, ped: usize, rel_before: u32) {
    let Some(handle) = entity_handle(ped) else { return };
    if history.iter().any(|&(p, h, _)| p == ped && h == handle) {
        return;
    }
    if history.len() >= 16 {
        history.remove(0);
    }
    history.push((ped, handle, rel_before));
}

fn lookup_recruited_orig_rel(history: &[(usize, u32, u32)], ped: usize, handle: u32) -> Option<u32> {
    history
        .iter()
        .rev()
        .find(|&&(p, h, _)| p == ped && (handle == 0 || h == handle))
        .map(|&(_, _, rel)| rel)
}

/// Configures `mandy` as a genuine the Xbox title player ally (`REL_PLAYER_ALLY` + companion config flag +
/// persistent `BlockNonTemporaryEvents`) and adds them to `player`'s native `PLAYER_GROUP`
/// (`CPedGroup` + `CPedGroupIntelligence` + `CTaskFollowLeaderInFormation`) so the Xbox title natively drives
/// on-foot navmesh following and vehicle boarding without ambient flee/panic/911-phone reactions.
/// Returns `(group, rel_before)`.
fn cached_player_group() -> Option<GroupId16> {
    let gid = GroupId16([
        CACHED_PLAYER_GROUP_LO.load(Ordering::Acquire),
        CACHED_PLAYER_GROUP_HI.load(Ordering::Acquire),
    ]);
    gid.is_valid().then_some(gid)
}

fn remember_player_group(gid: GroupId16) {
    if gid.is_valid() {
        CACHED_PLAYER_GROUP_LO.store(gid.0[0], Ordering::Release);
        CACHED_PLAYER_GROUP_HI.store(gid.0[1], Ordering::Release);
    }
}

/// Resolves the player's `CPedGroup` handle via `GET_PED_GROUP_INDEX`, falling back to the last
/// valid handle seen this session when the native returns null after a companion dismissal.
/// Returns `(group, used_cache)`.
pub(crate) unsafe fn resolve_player_group_locked(player: usize) -> (Option<GroupId16>, bool) {
    if let Some(gid) = unsafe { get_ped_group_index_locked(player) } {
        remember_player_group(gid);
        return (Some(gid), false);
    }
    (cached_player_group(), true)
}

unsafe fn join_player_group_locked(player: usize, mandy: usize, context: &str) -> (Option<GroupId16>, u32) {
    let (rel_before, rel_after, block_ok) = unsafe { configure_companion_ped_locked(mandy, true) };
    let (group_opt, used_cache) = unsafe { resolve_player_group_locked(player) };
    let Some(group) = group_opt else {
        tracing::warn!(
            "intimacy/bootycall: {context}: GET_PED_GROUP_INDEX(player={player:#x}) returned null and no cached player group is available (rel=0x{rel_before:08X}->0x{rel_after:08X} block_ev={block_ok})"
        );
        return (None, rel_before);
    };
    if used_cache {
        tracing::info!(
            "intimacy/bootycall: {context}: GET_PED_GROUP_INDEX(player={player:#x}) returned null -> using cached player group gid=({:#018x},{:#018x})",
            group.0[0],
            group.0[1],
        );
    }
    unsafe {
        let _ = set_group_separation_range_locked(&group, PLAYER_GROUP_SEPARATION_M);
        let _ = set_group_formation_locked(&group, 0);
        let _ = set_ped_as_group_member_locked(mandy, &group);
        let _ = set_ped_never_leaves_group_locked(mandy, &group, true);
    }
    let in_group = unsafe { is_ped_in_group_of_locked(mandy, &group, false) };
    if in_group {
        tracing::info!(
            "intimacy/bootycall: {context}: companion joined native CPedGroup gid=({:#018x},{:#018x}) in_group=true rel=0x{rel_before:08X}->0x{rel_after:08X} block_ev={block_ok}",
            group.0[0],
            group.0[1],
        );
    } else {
        tracing::warn!(
            "intimacy/bootycall: {context}: SET_PED_AS_GROUP_MEMBER called on gid=({:#018x},{:#018x}) but IS_PED_IN_GROUP_OF returned false! (rel=0x{rel_before:08X}->0x{rel_after:08X} block_ev={block_ok})",
            group.0[0],
            group.0[1],
        );
    }
    (Some(group), rel_before)
}

/// Removes `ped` from `player`'s native `CPedGroup`, clears `NeverLeavesGroup`, optionally
/// reverses companion flags/relationship/event-blocking, and flushes stale follow tasks via the
/// real `TASK::CLEAR_PED_TASKS_IMMEDIATELY` (`0x01C9_7670`) + `TASK::CLEAR_PED_TASKS` (`0x044F_75D0`).
unsafe fn release_ped_from_player_group_locked(
    ped: usize,
    group: Option<GroupId16>,
    unconfigure_orig_rel: Option<Option<u32>>,
    clear_tasks: bool,
    context: &str,
) -> bool {
    if !is_ped_live(ped) || local_player_ped() == Some(ped) {
        return false;
    }
    let eff_group = group.or_else(|| local_player_ped().and_then(|p| unsafe { resolve_player_group_locked(p).0 }));
    unsafe {
        if let Some(g) = eff_group {
            let _ = set_ped_never_leaves_group_locked(ped, &g, false);
        }
        let _ = remove_ped_from_group_locked(ped);
        if let Some(orig_rel) = unconfigure_orig_rel {
            unconfigure_companion_ped_locked(ped, orig_rel);
        }
        if clear_tasks {
            let _ = clear_ped_tasks_primary_locked(ped, true, true, true, true);
        }
    }
    let still_in = eff_group.is_some_and(|g| unsafe { is_ped_in_group_of_locked(ped, &g, false) });
    tracing::info!(
        "intimacy/bootycall: {context}: released ped={ped:#x} from CPedGroup (still_in={still_in}, unconfig={}, clear_tasks={clear_tasks})",
        unconfigure_orig_rel.is_some(),
    );
    !still_in
}

/// Removes `mandy` cleanly from `player`'s native `CPedGroup` so she stops following before scenes,
/// dismissal, or cleanup.
unsafe fn leave_player_group_locked(
    ped: usize,
    handle: u32,
    model_key: u64,
    group: Option<GroupId16>,
    unconfigure_orig_rel: Option<Option<u32>>,
    clear_tasks: bool,
    context: &str,
) {
    if !is_tracked_companion(ped, handle, model_key) {
        return;
    }
    unsafe {
        let _ = release_ped_from_player_group_locked(ped, group, unconfigure_orig_rel, clear_tasks, context);
    }
}

unsafe fn cleanup_all_locked(st: &mut BootycallState, destroy_ped: bool, reason: &str) {
    let model_key = st.active_spec.model_key;
    let effective_destroy = destroy_ped && !st.adopted_world_ped;
    if let Some((ped, handle)) = st.phase.tracked_mandy() {
        if is_ped_live(ped) && entity_handle(ped) == Some(handle) {
            crate::undress::clear_ped_nude_profile(ped);
        }
    }
    if st.focused {
        crate::undress::set_protected_companion_ped(0);
        ACTIVE_MANDY_PED.store(0, Ordering::Release);
        crate::prompt::hide_all();
        CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
        DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
        FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
        crate::furniture::clear_active_target();
        crate::furniture::clear_pending_scene();
        IN_BOOTYCALL_SCENE.store(false, Ordering::Release);
        ACTIVE_MANDY_HANDLE.store(0, Ordering::Release);
        ACTIVE_PAYING_CLIENT.store(false, Ordering::Release);

        unsafe {
            clear_native_blip_route_locked();
            set_native_gps_blip_locked(0);
        }

    }
    match st.phase {
        Phase::PickupWait { mandy, mandy_handle, blip_id, .. } => {
            if blip_id != 0 {
                unsafe { remove_native_blip_locked(blip_id) };
            }
            if is_tracked_companion(mandy, mandy_handle, model_key) {
                let orig_rel = lookup_recruited_orig_rel(&st.recruited_history, mandy, mandy_handle);
                unsafe {
                    unconfigure_companion_ped_locked(mandy, orig_rel);
                    if effective_destroy {
                        let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
                        queue_destroy_entity_locked(mandy);
                    }
                }
            }
        }
        Phase::Following { mandy, mandy_handle, blip_id, crib_blip_id, group, .. }
        | Phase::InScene { mandy, mandy_handle, blip_id, crib_blip_id, group } => {
            if blip_id != 0 {
                unsafe { remove_native_blip_locked(blip_id) };
            }
            if crib_blip_id != 0 {
                unsafe { remove_native_blip_locked(crib_blip_id) };
            }
            let orig_rel = lookup_recruited_orig_rel(&st.recruited_history, mandy, mandy_handle);
            unsafe {
                leave_player_group_locked(
                    mandy,
                    mandy_handle,
                    model_key,
                    group,
                    Some(orig_rel),
                    true,
                    "cleanup",
                )
            };
            if is_tracked_companion(mandy, mandy_handle, model_key) {
                unsafe {
                    if effective_destroy {
                        queue_destroy_entity_locked(mandy);
                    } else if st.adopted_world_ped {
                        if let Some(veh) = ped_current_vehicle(mandy) {
                            let _ = task_leave_vehicle_locked(mandy, veh, 0);
                        } else {
                            let _ = task_wander_standard_locked(mandy, DEFAULT_NAVMESH_FINAL_HEADING, 0);
                        }
                    }
                }
            }
        }
        Phase::Dismissing { mandy, mandy_handle, .. } => {
            if is_tracked_companion(mandy, mandy_handle, model_key) {
                let orig_rel = lookup_recruited_orig_rel(&st.recruited_history, mandy, mandy_handle);
                unsafe {
                    leave_player_group_locked(
                        mandy,
                        mandy_handle,
                        model_key,
                        None,
                        Some(orig_rel),
                        true,
                        "cleanup_dismissing",
                    );
                    if effective_destroy {
                        queue_destroy_entity_locked(mandy);
                    } else if st.adopted_world_ped {
                        if let Some(veh) = ped_current_vehicle(mandy) {
                            let _ = task_leave_vehicle_locked(mandy, veh, 0);
                        } else {
                            let _ = task_wander_standard_locked(mandy, DEFAULT_NAVMESH_FINAL_HEADING, 0);
                        }
                    }
                }
            }
        }
        Phase::ApproachingPickup { blip_id, .. } | Phase::StreamingModel { blip_id, .. } => {
            if blip_id != 0 {
                unsafe { remove_native_blip_locked(blip_id) };
            }
        }
        Phase::Idle => {}
    }

    if let Some(ref mut req) = st.model_req {
        unsafe { req.release_locked() };
    }
    st.model_req = None;
    st.look_response = None;
    st.apt_exit_door = None;
    st.interior_spawn_guard = None;
    st.floor_mismatch_since_ms = 0;
    st.flee_sample_ms = 0;
    st.flee_sample_dist = 0.0;
    st.last_flee_recover_ms = 0;
    st.phase = Phase::Idle;
    st.pending_start = false;
    st.pending_adopt = None;
    st.adopted_world_ped = false;
    st.pending_dismiss = false;
    st.pending_abort = false;
    st.pending_enter_scene = false;
    st.pending_exit_scene = false;
    st.paid = false;
    st.client_paid_base = false;
    st.client_paid_upsell = false;
    st.client_upsell_scene_pending = false;
    st.pending_incall_couch_target = None;
    st.pending_rejoin_after_apt_activity = false;
    HAS_SCRIPT_WORK.store(
        st.pending_cash_verify.is_some()
            || !st.pending_client_credits.is_empty()
            || st.pending_client_cash_verify.is_some(),
        Ordering::Release,
    );
    tracing::info!("intimacy/bootycall: cleaned up and returned to Idle ({reason})");
}

/// Resets mod-side companion state cleanly during save-load / world teardown without invoking
/// native blip, task, or ped-destroy calls on a half-torn-down world (while still unlinking any
/// active `CModelRequest` from `CStreaming` before dropping the pinned `Box`).
unsafe fn reset_state_for_world_teardown_locked(st: &mut BootycallState, reason: &str) {
    // A world reload invalidates entity pointers. Only forget the local mapping.
    if let Some((ped, _)) = st.phase.tracked_mandy() {
        crate::undress::clear_ped_nude_profile(ped);
    }
    if st.focused {
        crate::undress::set_protected_companion_ped(0);
        ACTIVE_MANDY_PED.store(0, Ordering::Release);
        crate::prompt::hide_all();
        CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
        DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
        FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
        crate::furniture::clear_active_target();
        crate::furniture::clear_pending_scene();
        IN_BOOTYCALL_SCENE.store(false, Ordering::Release);
        ACTIVE_MANDY_HANDLE.store(0, Ordering::Release);
        ACTIVE_PAYING_CLIENT.store(false, Ordering::Release);
    }
    if let Some(ref mut req) = st.model_req {
        unsafe { req.release_locked() };
    }
    st.model_req = None;
    st.look_response = None;
    st.apt_exit_door = None;
    st.interior_spawn_guard = None;
    st.floor_mismatch_since_ms = 0;
    st.flee_sample_ms = 0;
    st.flee_sample_dist = 0.0;
    st.last_flee_recover_ms = 0;
    st.phase = Phase::Idle;
    st.pending_start = false;
    st.pending_adopt = None;
    st.adopted_world_ped = false;
    st.pending_dismiss = false;
    st.pending_abort = false;
    st.pending_enter_scene = false;
    st.pending_exit_scene = false;
    st.paid = false;
    st.client_paid_base = false;
    st.client_paid_upsell = false;
    st.client_upsell_scene_pending = false;
    st.pending_client_credits.clear();
    st.pending_client_cash_verify = None;
    st.pending_incall_couch_target = None;
    st.pending_rejoin_after_apt_activity = false;
    st.pending_cash_verify = None;
    st.recruited_history.clear();
    if st.focused {
        DISMISS_ALL_PENDING.store(false, Ordering::Release);
        HAS_SCRIPT_WORK.store(false, Ordering::Release);
    }
    tracing::info!("intimacy/bootycall: world teardown reset -> Idle ({reason})");
}

/// Runs safely on the game's script thread right before `RVA_NATIVES_LOCK` is released.
/// Throttled to ~10 Hz (100 ms) unless an immediate command (`pending_*`) is queued.
pub unsafe fn pump_script_thread_locked(now_ms: u64) {
    let Ok(mut st) = STATE.try_lock() else { return };

    let immediate = st.pending_start
        || st.pending_adopt.is_some()
        || st.pending_dismiss
        || st.pending_abort
        || st.pending_enter_scene
        || st.pending_exit_scene
        || st.pending_rejoin_after_apt_activity
        || !st.pending_client_credits.is_empty()
        || DISMISS_ALL_PENDING.load(Ordering::Acquire);
    if !immediate {
        let last = LAST_PUMP_MS.load(Ordering::Relaxed);
        if now_ms.saturating_sub(last) < 100 {
            return;
        }
    }
    LAST_PUMP_MS.store(now_ms, Ordering::Relaxed);

    // Both older and newer guests may finish streaming first.
    let mut occupied: Vec<Vec3> = st.others.iter().chain(std::iter::once(&st.current))
        .filter_map(|g| {
            let (ped, handle) = g.phase.tracked_mandy()?;
            if !is_tracked_companion(ped, handle, g.active_spec.model_key) { return None; }
            entity_world_pos(ped)
        }).collect();
    let mut dismissed = Vec::new();
    let abort = st.pending_abort || !crate::is_enabled() || !crate::phone::is_bootycall_enabled();
    // The frame tick stops the scene first. Wait for the native unlock.
    if is_dismiss_all_pending() && !abort && (in_companion_scene() || crate::undress::has_pending_entity_cmds()) {
        return;
    }
    let dismiss = DISMISS_ALL_PENDING.swap(false, Ordering::AcqRel);
    let Guests { current, others } = &mut *st;
    for guest in others.iter_mut() {
        if dismiss && !abort {
            if let Some((ped, handle)) = guest.phase.tracked_mandy() {
                if is_tracked_companion(ped, handle, guest.active_spec.model_key) {
                    dismissed.push(ped);
                }
            }
            unsafe { cleanup_all_locked(guest, true, "dismiss all followers") };
        } else {
            guest.pending_abort |= abort;
            unsafe { pump_guest_locked(guest, now_ms, None, &occupied, &[]) };
            if let Some((ped, handle)) = guest.phase.tracked_mandy() {
                if is_tracked_companion(ped, handle, guest.active_spec.model_key) {
                    if let Some(pos) = entity_world_pos(ped) {
                        occupied.push(pos);
                    }
                }
            }
        }
    }
    unsafe { pump_guest_locked(current, now_ms, dismiss.then_some(dismissed), &occupied, others) };
    st.promote();
    if let Some((ped, handle)) = st.phase.tracked_mandy() {
        if !matches!(st.phase, Phase::Dismissing { .. }) && is_tracked_companion(ped, handle, st.active_spec.model_key) {
            ACTIVE_MODEL_KEY.store(st.active_spec.model_key, Ordering::Release);
            ACTIVE_MANDY_HANDLE.store(handle, Ordering::Release);
            ACTIVE_PAYING_CLIENT.store(st.active_spec.is_paying_client, Ordering::Release);
            ACTIVE_MANDY_PED.store(ped, Ordering::Release);
            if st.adopted_world_ped {
                crate::undress::set_protected_companion_ped(ped);
            }
        }
    }
    if st.has_tasks() || !st.others.is_empty() {
        HAS_SCRIPT_WORK.store(true, Ordering::Release);
    }
}

unsafe fn pump_guest_locked(
    mut st: &mut BootycallState, now_ms: u64, dismissed: Option<Vec<usize>>,
    occupied: &[Vec3], other_guests: &[BootycallState],
) {
    // 0. Handle explicit abort or mod-disabled shutdown first.
    if st.pending_abort || !crate::is_enabled() || !crate::phone::is_bootycall_enabled() {
        st.pending_cash_verify = None;
        unsafe { cleanup_all_locked(&mut st, true, "mod disabled or aborted") };
        return;
    }

    // 0b. Complete any pending post-dismissal cash verification & HUD refresh (~400 ms after CInventory op).
    if let Some(pv) = st.pending_cash_verify {
        if now_ms >= pv.verify_at_ms {
            st.pending_cash_verify = None;
            if local_player_ped().is_some_and(is_ped_live) {
                unsafe { crate::rva::refresh_native_hud_cash_locked() };
                if let Some(after) = unsafe { crate::rva::snapshot_player_cash_locked() } {
                    let d_wallet = after.sp_96f2 - pv.before.sp_96f2;
                    let d_total = after.total - pv.before.total;
                    tracing::info!(
                        "intimacy[cash]: verified post-dismissal payment for '{}' (deduct=${}, op_id=0x{:08X}): Wallet {} -> {} (delta={:+}), total {} -> {} (delta={:+})",
                        pv.companion_name,
                        pv.deducted_usd,
                        pv.op_id,
                        pv.before.sp_96f2,
                        after.sp_96f2,
                        d_wallet,
                        pv.before.total,
                        after.total,
                        d_total,
                    );
                }
            }
        }
    }

    // 0b2. Drain queued real persisted Green Wallet credits from Lucia's paying incall clients.
    if let Some(credit) = st.pending_client_credits.pop() {
        if local_player_ped().is_some_and(is_ped_live) {
            let res = unsafe { crate::rva::add_player_cash_locked(credit.amount_usd) };
            crate::rva::play_text_alert_sound();
            if let Some(r) = res {
                st.pending_client_cash_verify = Some(PendingClientCashVerify {
                    client_name: credit.client_name,
                    added_usd: credit.amount_usd,
                    op_id: r.op_id,
                    before: r.before,
                    verify_at_ms: now_ms.saturating_add(450),
                });
                let display_bal = if r.before.is_sp_inv {
                    r.after_immediate
                        .sp_96f2
                        .max(r.before.sp_96f2 + credit.amount_usd as i64)
                } else {
                    r.after_immediate
                        .total
                        .max(r.before.total + credit.amount_usd as i64)
                };
                let body = if credit.is_tip {
                    format!(
                        "+${} tip from {}! (Cash: ${display_bal})",
                        credit.amount_usd, credit.client_name
                    )
                } else {
                    format!(
                        "{} paid you +${} (Cash: ${display_bal})",
                        credit.client_name, credit.amount_usd
                    )
                };
                crate::undress::request_toast(credit.toast_title, &body, 4.0);
                tracing::info!(
                    "intimacy[incall-cash]: credited +${} from '{}' (title='{}', is_tip={}, op_id=0x{:08X})",
                    credit.amount_usd,
                    credit.client_name,
                    credit.toast_title,
                    credit.is_tip,
                    r.op_id
                );
            } else {
                tracing::warn!(
                    "intimacy[incall-cash]: add_player_cash_locked(+${}) returned None for '{}'",
                    credit.amount_usd,
                    credit.client_name
                );
            }
        }
    }

    if let Some(pv) = st.pending_client_cash_verify {
        if now_ms >= pv.verify_at_ms {
            st.pending_client_cash_verify = None;
            if local_player_ped().is_some_and(is_ped_live) {
                unsafe { crate::rva::refresh_native_hud_cash_locked() };
                if let Some(after) = unsafe { crate::rva::snapshot_player_cash_locked() } {
                    let d_wallet = after.sp_96f2 - pv.before.sp_96f2;
                    tracing::info!(
                        "intimacy[incall-cash]: verified +${} from '{}' (op_id=0x{:08X}): Wallet {} -> {} (delta={:+})",
                        pv.added_usd,
                        pv.client_name,
                        pv.op_id,
                        pv.before.sp_96f2,
                        after.sp_96f2,
                        d_wallet
                    );
                }
            }
        }
    }

    // 0c. Handle "Dismiss All Followers" from Pause Menu -> Mod Settings -> Intimacy.
    // Works even from `Phase::Idle` and sweeps EVERY non-story follower in the player's `CPedGroup`
    // plus any previously recruited companion ped still alive in `CPedPool`.
    if let Some(mut dismissed_peds) = dismissed {
        if let Some((tracked_ped, tracked_h)) = st.phase.tracked_mandy() {
            if tracked_ped != 0 && is_ped_live(tracked_ped) && entity_handle(tracked_ped) == Some(tracked_h) {
                dismissed_peds.push(tracked_ped);
            }
        }
        if !matches!(st.phase, Phase::Idle) {
            unsafe { cleanup_all_locked(&mut st, true, "dismiss all followers") };
        }
        if let Some(player) = local_player_ped().filter(|&p| is_ped_live(p)) {
            let player_group = unsafe { resolve_player_group_locked(player).0 };
            let mut extra: Vec<(usize, Option<u32>)> = Vec::new();
            for_each_live_ped(player, |ped, _, _| {
                if is_ped_dead_or_dying(ped) || dismissed_peds.contains(&ped) {
                    return;
                }
                let h = entity_handle(ped).unwrap_or(0);
                let hist_rel = lookup_recruited_orig_rel(&st.recruited_history, ped, h);
                let in_group = player_group.is_some_and(|g| unsafe { is_ped_in_group_of_locked(ped, &g, false) });
                if !in_group && hist_rel.is_none() {
                    return;
                }
                // Never kick story protagonists (Jason/Lucia) out of story mission groups unless
                // VISF explicitly recruited them.
                if hist_rel.is_none() && (is_jason_ped(ped) || is_lucia_ped(ped)) {
                    return;
                }
                extra.push((ped, hist_rel));
            });
            for (ped, orig_rel) in extra {
                unsafe {
                    let _ = release_ped_from_player_group_locked(
                        ped,
                        player_group,
                        Some(orig_rel),
                        true,
                        "dismiss_all",
                    );
                    if let Some(veh) = ped_current_vehicle(ped) {
                        let _ = task_leave_vehicle_locked(ped, veh, 0);
                    } else {
                        let _ = task_wander_standard_locked(ped, DEFAULT_NAVMESH_FINAL_HEADING, 0);
                    }
                }
                dismissed_peds.push(ped);
            }
        }
        st.recruited_history.clear();
        let count = dismissed_peds.len();
        let body = if count == 0 {
            "No active followers found.".to_owned()
        } else if count == 1 {
            "Dismissed 1 follower.".to_owned()
        } else {
            format!("Dismissed {count} followers.")
        };
        crate::undress::request_toast("FOLLOWERS", &body, 3.5);
        tracing::info!("intimacy/bootycall: 'Dismiss All Followers' complete (dismissed={count})");
        HAS_SCRIPT_WORK.store(st.pending_cash_verify.is_some(), Ordering::Release);
        return;
    }

    // 1b. Handle adopting a live world ped recruited via native Club / Street Flirting!
    if let Some((ped, display_name, is_club)) = st.pending_adopt.take() {
        if !matches!(st.phase, Phase::Idle) {
            unsafe { cleanup_all_locked(&mut st, true, "restarting for live flirt adoption") };
            HAS_SCRIPT_WORK.store(true, Ordering::Release);
        }
        let Some(player) = local_player_ped().filter(|&p| is_ped_live(p)) else {
            unsafe { reset_state_for_world_teardown_locked(&mut st, "no player on adopt") };
            return;
        };
        let Some(protag) = active_protagonist() else {
            unsafe { reset_state_for_world_teardown_locked(&mut st, "unknown protagonist on adopt") };
            return;
        };
        if is_on_mission() || is_ped_dead_or_dying(player) || !is_ped_live(ped) || is_ped_dead_or_dying(ped) {
            unsafe { cleanup_all_locked(&mut st, false, "ineligible state on adopt") };
            return;
        }
        let (Some(mandy_handle), Some(model_key), Some(mpos), Some(ppos)) = (
            entity_handle(ped),
            ped_model_key64(ped),
            entity_world_pos(ped),
            entity_world_pos(player),
        ) else {
            unsafe { cleanup_all_locked(&mut st, false, "missing handle/model/pos on adopt") };
            return;
        };

        let is_male = crate::rva::is_ped_male_human(ped);
        let (female_profile, male_profile) = if is_male {
            let male_profile = crate::undress::detect_male_profile_for_ped(ped);
            crate::undress::register_ped_male_nude_profile(ped, male_profile);
            (FemaleNudeProfile::lucia_default(), Some(male_profile))
        } else {
            let female_profile = crate::undress::detect_female_profile_for_ped(ped);
            crate::undress::register_ped_nude_profile(ped, female_profile);
            (female_profile, None)
        };
        crate::undress::set_protected_companion_ped(ped);
        // Strangers is an app on Jason's phone.
        let display_name = if protag == ActiveProtagonist::Jason {
            crate::strangers::remember(ped, model_key, mpos, is_club).unwrap_or(display_name)
        } else {
            display_name
        };

        let spec = CompanionSpec {
            display_name,
            model_key,
            outfit_id: None,
            prompt_name_hash: 0,
            pickup_pos: mpos,
            pickup_area_name: if is_club { "the club" } else { "Vice City" },
            requires_pipework: false,
            is_mandy_bootycall: false,
            rate_usd: 0,
            is_paying_client: false,
            client_request_kind: None,
            nude_profile: female_profile,
            male_nude_profile: male_profile,
        };
        st.owner_protagonist = protag;
        st.active_spec = spec;
        st.adopted_world_ped = true;
        st.paid = true;
        st.apt_exit_door = None;
        st.floor_mismatch_since_ms = 0;
        st.flee_sample_ms = 0;
        st.flee_sample_dist = 0.0;
        st.last_flee_recover_ms = 0;

        unsafe {
            crate::rva::clear_ped_tasks_real_locked(ped);
        }
        let (group, rel_before) = unsafe { join_player_group_locked(player, ped, "flirt_adopt") };
        record_recruited_ped(&mut st.recruited_history, ped, rel_before);
        let blip_id = unsafe { create_native_blip_at_coords_locked(mpos, BLIP_STYLE_OBJECTIVE, BLIP_SPRITE_PARTNER, display_name) };
        let at_safe = is_in_any_safehouse_live(ppos);
        let crib_blip_id = if !at_safe {
            let (home_lbl, home_pos) = nearest_safehouse_for_gps(ppos, protag);
            let cid = unsafe { create_native_blip_at_coords_locked(home_pos, BLIP_STYLE_OBJECTIVE, 0, home_lbl) };
            if st.focused && cid != 0 {
                unsafe {
                    add_native_blip_modifier_locked(cid, BLIP_MODIFIER_GPS_WAYPOINT);
                    set_native_gps_blip_locked(cid);
                    let _ = set_native_blip_route_locked(cid);
                }
            }
            cid
        } else {
            0
        };
        st.phase = Phase::Following {
            mandy: ped,
            mandy_handle,
            blip_id,
            crib_blip_id,
            group,
            last_blip_ms: now_ms,
            last_log_ms: now_ms,
        };
        tracing::info!(
            "intimacy/bootycall: ADOPTED live world {} '{display_name}' (ped={ped:#x}, handle={mandy_handle:#x}, model={model_key:#018x}, is_club={is_club}, genitals={:#x}, blip={blip_id}, crib_blip={crib_blip_id})",
            if is_male { "man" } else { "woman" },
            male_profile.map_or(female_profile.genitals, |male| male.genitals)
        );
    }

    // 1. Handle a new bootycall / Fappages companion invite starting!
    if st.pending_start {
        st.pending_start = false;
        st.adopted_world_ped = false;
        let next_spec = st.pending_spec.take().unwrap_or_else(CompanionSpec::mandy);
        debug_assert!(matches!(st.phase, Phase::Idle));
        st.active_spec = next_spec;
        st.paid = false;
        st.client_paid_base = false;
        st.client_paid_upsell = false;
        st.client_upsell_scene_pending = false;
        st.pending_incall_couch_target = None;
        st.pending_rejoin_after_apt_activity = false;

        let Some(player) = local_player_ped() else {
            unsafe { cleanup_all_locked(&mut st, false, "no player ped on invite") };
            return;
        };
        let Some(protag) = active_protagonist() else {
            unsafe { reset_state_for_world_teardown_locked(&mut st, "unknown protagonist on invite") };
            return;
        };
        st.owner_protagonist = protag;
        if !is_ped_live(player)
            || (crate::fappages::siren::is_guest(&next_spec)
                && (protag != ActiveProtagonist::Lucia || !crate::fappages::siren::owns_player()))
            || (next_spec.requires_pipework && !is_pipework_completed())
            || is_on_mission()
            || is_ped_dead_or_dying(player)
        {
            unsafe { reset_state_for_world_teardown_locked(&mut st, "ineligible state on invite") };
            return;
        }
        let Some(ppos) = entity_world_pos(player) else {
            unsafe { cleanup_all_locked(&mut st, false, "no player pos on invite") };
            return;
        };
        // Anti-clone adoption for protagonist partners (Lucia / Jason): if the real world protagonist
        // is already loaded in `CPedPool`, adopt them directly into `PLAYER_GROUP` instead of spawning a clone!
        let mut adopted_protag = false;
        if next_spec.model_key == LUCIA_MODEL_KEY || next_spec.model_key == JASON_MODEL_KEY {
            let mut existing_live: Option<(usize, u32, Vec3)> = None;
            let mut best_d = f32::MAX;
            for_each_live_ped(player, |ped, pos, _| {
                if !is_ped_dead_or_dying(ped) && is_ped_model(ped, next_spec.model_key) {
                    if let Some(h) = entity_handle(ped) {
                        let d = ppos.dist(pos);
                        if d < best_d {
                            best_d = d;
                            existing_live = Some((ped, h, pos));
                        }
                    }
                }
            });
            if let Some((ped, mandy_handle, mpos)) = existing_live {
                adopted_protag = true;
                st.adopted_world_ped = true;
                st.paid = true;
                st.apt_exit_door = None;
                st.floor_mismatch_since_ms = 0;
                st.flee_sample_ms = 0;
                st.flee_sample_dist = 0.0;
                st.last_flee_recover_ms = 0;
                if let Some(mp) = next_spec.male_nude_profile {
                    crate::undress::register_ped_male_nude_profile(ped, mp);
                } else {
                    crate::undress::register_ped_nude_profile(ped, next_spec.nude_profile);
                }
                unsafe { crate::rva::clear_ped_tasks_real_locked(ped) };
                let (group, rel_before) = unsafe { join_player_group_locked(player, ped, "protag_whatup_adopt") };
                record_recruited_ped(&mut st.recruited_history, ped, rel_before);
                let blip_id = unsafe {
                    create_native_blip_at_coords_locked(
                        mpos,
                        BLIP_STYLE_OBJECTIVE,
                        BLIP_SPRITE_PARTNER,
                        next_spec.display_name,
                    )
                };
                let at_safe = is_in_any_safehouse_live(ppos);
                let crib_blip_id = if !at_safe {
                    let (home_lbl, home_pos) = nearest_safehouse_for_gps(ppos, protag);
                    let cid = unsafe { create_native_blip_at_coords_locked(home_pos, BLIP_STYLE_OBJECTIVE, 0, home_lbl) };
                    if st.focused && cid != 0 {
                        unsafe {
                            add_native_blip_modifier_locked(cid, BLIP_MODIFIER_GPS_WAYPOINT);
                            set_native_gps_blip_locked(cid);
                            let _ = set_native_blip_route_locked(cid);
                        }
                    }
                    cid
                } else {
                    0
                };
                st.phase = Phase::Following {
                    mandy: ped,
                    mandy_handle,
                    blip_id,
                    crib_blip_id,
                    group,
                    last_blip_ms: now_ms,
                    last_log_ms: now_ms,
                };
                tracing::info!(
                    "intimacy/bootycall: anti-clone adopted live world protagonist '{}' (ped={ped:#x}, handle={mandy_handle:#x}, dist={best_d:.1}m)",
                    next_spec.display_name
                );
            }
        }
        if !adopted_protag {
            let mode = select_spawn_mode_live(ppos);
            st.apt_exit_door = None;
            st.floor_mismatch_since_ms = 0;
            st.flee_sample_ms = 0;
            st.flee_sample_dist = 0.0;
            st.last_flee_recover_ms = 0;
            if should_defer_pickup_spawn_for(mode, ppos, next_spec.pickup_pos)
                || (next_spec.is_paying_client && mode == SpawnMode::PickupAtMandyHouse)
            {
                let blip_id = unsafe {
                    create_companion_pickup_blip_locked(next_spec.pickup_pos, next_spec.display_name, st.focused)
                };
                let toast_msg = if next_spec.is_paying_client {
                    let req = next_spec
                        .client_request_kind
                        .map_or("VIP Incall", |k| k.short_label());
                    format!(
                        "Head back to your Crosstown apartment — {} will meet you there for {} (+${}).",
                        next_spec.display_name, req, next_spec.rate_usd
                    )
                } else {
                    let pron = if next_spec.is_male() { "him" } else { "her" };
                    format!(
                        "{} is waiting outside {} — go pick {pron} up.",
                        next_spec.display_name, next_spec.pickup_area_name
                    )
                };
                crate::undress::request_toast(&next_spec.display_name.to_uppercase(), &toast_msg, 5.0);
                st.phase = Phase::ApproachingPickup {
                    blip_id,
                    started_ms: now_ms,
                };
                tracing::info!(
                    "intimacy/bootycall: starting {mode:?} for '{}' — player is {:.1}m away (> {:.0}m), placing pickup blip_id={blip_id} and deferring spawn until nearby",
                    next_spec.display_name,
                    ppos.dist_2d(next_spec.pickup_pos),
                    PICKUP_SPAWN_RADIUS_M
                );
            } else {
                let spawn_pos = match mode {
                    SpawnMode::PickupAtMandyHouse => next_spec.pickup_pos,
                    SpawnMode::WalkUpAtJasonsCrib => {
                        let (pos, exit_door) = resolve_mode_b_spawn_live(ppos);
                        st.apt_exit_door = exit_door;
                        pos
                    }
                };
                st.model_req = Some(PinnedPedModelReq::new_boxed());
                st.phase = Phase::StreamingModel {
                    mode,
                    spawn_pos,
                    blip_id: 0,
                    started_ms: now_ms,
                    look_checked: false,
                    pipework_look: None,
                    look_wait_start_ms: 0,
                };
                tracing::info!(
                    "intimacy/bootycall: starting {mode:?} for '{}' — streaming model {:#018x} for spawn ({:.2}, {:.2}, {:.2})",
                    next_spec.display_name,
                    next_spec.model_key,
                    spawn_pos.x,
                    spawn_pos.y,
                    spawn_pos.z
                );
            }
        }
    }

    // 2. Global runtime abort guards while active (except Idle).
    if matches!(st.phase, Phase::Idle) {
        if !st.focused { return; }
        let live_partner = LIVE_PARTNER_PED.load(Ordering::Acquire);
        let partner_is_male = LIVE_PARTNER_IS_MALE.load(Ordering::Acquire);
        let mut keep_work = st.pending_cash_verify.is_some()
            || !st.pending_client_credits.is_empty()
            || st.pending_client_cash_verify.is_some();
        if partner_prompts_enabled() && live_partner != 0 && is_ped_live(live_partner) && !is_ped_dead_or_dying(live_partner) {
            if let (Some(player), Some(mpos)) = (
                local_player_ped().filter(|&p| is_ped_live(p) && !is_ped_dead_or_dying(p)),
                entity_world_pos(live_partner),
            ) {
                if let Some(ppos) = entity_world_pos(player) {
                    let pveh = ped_current_vehicle(player);
                    let mveh = ped_current_vehicle(live_partner);
                    let phone_open = crate::rva::is_cellphone_active();
                    let modal_open = crate::native_ui::is_modal_open();
                    let scene_active = crate::is_scene_active();
                    let escort_busy = crate::escort::is_active_dance_or_solicit_fast()
                        || crate::escort::has_script_work();
                    let at_safehouse = is_in_any_safehouse_live(ppos);
                    let dist = ppos.dist(mpos);
                    let partner_name = if partner_is_male { "Jason" } else { "Lucia" };
                    let can_interact = !phone_open
                        && !modal_open
                        && !scene_active
                        && !escort_busy
                        && !is_on_mission()
                        && ((pveh.is_some() && pveh == mveh)
                            || (pveh.is_none() && mveh.is_none() && dist <= LIVE_PARTNER_PROMPT_DIST_M));
                    if can_interact {
                        keep_work = true;
                        let show_onfoot = crate::is_kbm_input_active() || crate::lt_interact_held();
                        let player_yaw = crate::rva::entity_yaw(player);
                        if let Some((prim, sec)) = crate::furniture::scan_context_targets(
                            player,
                            live_partner,
                            ppos,
                            player_yaw,
                            mpos,
                            at_safehouse,
                            pveh,
                            mveh,
                            now_ms,
                        ) {
                            if prim.kind.is_car() || show_onfoot {
                                CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                                DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                                FURNITURE_PROMPT_VISIBLE.store(true, Ordering::Release);
                                let p_lbl = format!("Use {} with {partner_name}", prim.kind.prompt_noun());
                                let s_lbl = sec.map(|t| format!("Use {} with {partner_name}", t.kind.prompt_noun()));
                                crate::prompt::set_furniture_prompts(
                                    Some(&p_lbl),
                                    s_lbl.as_deref(),
                                    prim.kind.is_car(),
                                    None,
                                );
                            } else {
                                CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                                DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                                FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                                if !crate::fappages::wants_book_prompt() {
                                    crate::prompt::hide_all();
                                }
                            }
                        } else if pveh.is_none() && mveh.is_none() && show_onfoot {
                            FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                            CRIB_PROMPTS_VISIBLE.store(true, Ordering::Release);
                            DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                            let kb = crate::keybinds::current();
                            let primary_bind = if crate::is_kbm_input_active() {
                                crate::keybinds::crib_kb_to_icon_pad(kb.get(crate::keybinds::Action::SpendTime))
                                    .unwrap_or(crate::keybinds::PadBind::NONE)
                            } else {
                                crate::keybinds::PadBind::NONE
                            };
                            let p_lbl = format!("Spend Time With {partner_name}");
                            crate::prompt::set_prompts_with_binds(
                                Some(&p_lbl),
                                primary_bind,
                                None,
                                crate::keybinds::PadBind::NONE,
                            );
                        } else {
                            CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                            DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                            FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                            if !crate::fappages::wants_book_prompt() {
                                crate::prompt::hide_all();
                            }
                        }
                    } else if clear_partner_visibility() {
                        crate::furniture::clear_active_target();
                        if !crate::fappages::wants_book_prompt() {
                            crate::prompt::hide_all();
                        }
                    }
                }
            }
        } else if clear_partner_visibility() {
            crate::furniture::clear_active_target();
            if !crate::fappages::wants_book_prompt() {
                crate::prompt::hide_all();
            }
        }
        if !keep_work {
            HAS_SCRIPT_WORK.store(false, Ordering::Release);
        }
        return;
    }

    let spec = st.active_spec;

    let Some(player) = local_player_ped() else {
        unsafe { reset_state_for_world_teardown_locked(&mut st, "player ped gone (save load / world teardown)") };
        return;
    };
    if !is_ped_live(player) {
        unsafe { reset_state_for_world_teardown_locked(&mut st, "player ped not live (save load / world teardown)") };
        return;
    }
    if spec.requires_pipework && !is_pipework_completed() {
        unsafe { reset_state_for_world_teardown_locked(&mut st, "Pipework not completed (pre-Pipework save loaded)") };
        return;
    }
    if is_on_mission() {
        unsafe { cleanup_all_locked(&mut st, true, "story mission started") };
        return;
    }
    if active_protagonist() != Some(st.owner_protagonist) {
        if let Some((m, h)) = st.phase.tracked_mandy() {
            if !is_tracked_companion(m, h, spec.model_key) {
                unsafe {
                    reset_state_for_world_teardown_locked(
                        &mut st,
                        "save load wiped/reused companion slot on protagonist switch",
                    )
                };
                return;
            }
        }
        unsafe { cleanup_all_locked(&mut st, true, "switched protagonist") };
        return;
    }
    if is_ped_dead_or_dying(player) {
        unsafe { cleanup_all_locked(&mut st, true, "Jason dead or dying") };
        return;
    }
    let Some(ppos) = entity_world_pos(player) else {
        return;
    };

    // 3. Process scene transitions requested from `lib.rs`.
    if st.pending_enter_scene {
        st.pending_enter_scene = false;
        crate::prompt::hide_all();
        CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
        if let Phase::Following { mandy, mandy_handle, blip_id, crib_blip_id, group, .. } = st.phase {
            if crib_blip_id != 0 {
                unsafe {
                    if st.focused {
                        clear_native_blip_route_locked();
                        set_native_gps_blip_locked(0);
                    }
                    remove_native_blip_locked(crib_blip_id);
                }
            }
            unsafe {
                leave_player_group_locked(
                    mandy,
                    mandy_handle,
                    spec.model_key,
                    group,
                    None,
                    false,
                    "enter_scene",
                )
            };
            st.phase = Phase::InScene { mandy, mandy_handle, blip_id, crib_blip_id: 0, group };
        }
    }
    if st.pending_exit_scene {
        // Wait until `EntityCmd::Unlock` (which clears tasks, moves both peds to safe separated
        // ground spots, unfreezes, and re-enables collision at `tid == 0`) has drained BEFORE
        // re-joining `CPedGroup` so the follow AI never starts walking while locked/overlapping.
        if !crate::undress::has_pending_entity_cmds() {
            st.pending_exit_scene = false;
            if let Phase::InScene { mandy, mandy_handle, blip_id, crib_blip_id, .. } = st.phase {
                if !is_tracked_companion(mandy, mandy_handle, spec.model_key) {
                    unsafe { reset_state_for_world_teardown_locked(&mut st, "companion gone on scene exit") };
                    return;
                }
                let (group, rel_before) = unsafe { join_player_group_locked(player, mandy, "exit_scene") };
                record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                st.flee_sample_ms = 0;
                st.phase = Phase::Following {
                    mandy,
                    mandy_handle,
                    blip_id,
                    crib_blip_id,
                    group,
                    last_blip_ms: now_ms,
                    last_log_ms: now_ms,
                };
            }
        }
    }

    // 4. Process user's "Send Mandy Home" dismissal request.
    if st.pending_dismiss {
        st.pending_dismiss = false;
        crate::prompt::hide_all();
        CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
        match st.phase {
            Phase::PickupWait { mandy, mandy_handle, blip_id, .. } => {
                if blip_id != 0 {
                    unsafe {
                        if st.focused {
                            clear_native_blip_route_locked();
                            set_native_gps_blip_locked(0);
                        }
                        remove_native_blip_locked(blip_id);
                    }
                }
                start_dismissal_locked(&mut st, mandy, mandy_handle, None, ppos, now_ms);
            }
            Phase::Following { mandy, mandy_handle, blip_id, crib_blip_id, group, .. } => {
                unsafe {
                    if st.focused {
                        clear_native_blip_route_locked();
                        set_native_gps_blip_locked(0);
                    }
                    if blip_id != 0 {
                        remove_native_blip_locked(blip_id);
                    }
                    if crib_blip_id != 0 {
                        remove_native_blip_locked(crib_blip_id);
                    }
                }
                start_dismissal_locked(&mut st, mandy, mandy_handle, group, ppos, now_ms);
            }
            _ => {
                unsafe { cleanup_all_locked(&mut st, true, "dismissed before spawn") };
            }
        }
        return;
    }

    // 5. Advance current state machine phase.
    match st.phase {
        Phase::Idle => {
            if st.pending_cash_verify.is_none()
                && st.pending_client_credits.is_empty()
                && st.pending_client_cash_verify.is_none()
            {
                HAS_SCRIPT_WORK.store(false, Ordering::Release);
            }
        }

        Phase::ApproachingPickup { blip_id, started_ms } => {
            if now_ms.saturating_sub(started_ms) > PICKUP_TIMEOUT_MS {
                unsafe { cleanup_all_locked(&mut st, false, "pickup approach expired") };
                return;
            }
            if spec.is_paying_client {
                // Paying incall client waits until Lucia steps inside her apartment (or any safehouse)
                // so MLO interior collision is 100% loaded, then walks in through the doorway/foyer!
                if is_in_any_safehouse_live(ppos) && ped_current_vehicle(player).is_none() {
                    if blip_id != 0 {
                        unsafe {
                            if st.focused {
                                clear_native_blip_route_locked();
                                set_native_gps_blip_locked(0);
                            }
                            remove_native_blip_locked(blip_id);
                        }
                    }
                    let (spawn_pos, exit_door) = resolve_mode_b_spawn_live(ppos);
                    st.apt_exit_door = exit_door;
                    st.model_req = Some(PinnedPedModelReq::new_boxed());
                    st.phase = Phase::StreamingModel {
                        mode: SpawnMode::WalkUpAtJasonsCrib,
                        spawn_pos,
                        blip_id: 0,
                        started_ms: now_ms,
                        look_checked: false,
                        pipework_look: None,
                        look_wait_start_ms: 0,
                    };
                    tracing::info!(
                        "intimacy/bootycall: Lucia arrived inside safehouse -> streaming paying incall client '{}' at foyer ({:.2},{:.2},{:.2})",
                        spec.display_name,
                        spawn_pos.x,
                        spawn_pos.y,
                        spawn_pos.z
                    );
                }
                return;
            }
            let dist_2d = ppos.dist_2d(spec.pickup_pos);
            if dist_2d <= PICKUP_SPAWN_RADIUS_M {
                st.model_req = Some(PinnedPedModelReq::new_boxed());
                st.phase = Phase::StreamingModel {
                    mode: SpawnMode::PickupAtMandyHouse,
                    spawn_pos: spec.pickup_pos,
                    blip_id,
                    started_ms: now_ms,
                    look_checked: false,
                    pipework_look: None,
                    look_wait_start_ms: 0,
                };
                tracing::info!(
                    "intimacy/bootycall: Jason approached {} (dist_2d={dist_2d:.1}m <= {:.0}m) -> streaming '{}' (reusing blip_id={blip_id})",
                    spec.pickup_area_name,
                    PICKUP_SPAWN_RADIUS_M,
                    spec.display_name
                );
            }
        }

        Phase::StreamingModel {
            mode,
            spawn_pos,
            blip_id: existing_blip_id,
            started_ms,
            mut look_checked,
            mut pipework_look,
            mut look_wait_start_ms,
        } => {
            if now_ms.saturating_sub(started_ms) > MODEL_STREAM_TIMEOUT_MS {
                tracing::warn!("intimacy/bootycall: '{}' streaming timed out after 15s", spec.display_name);
                crate::undress::request_toast(
                    &spec.display_name.to_uppercase(),
                    &format!("{} couldn't make it right now — try again.", spec.display_name),
                    4.5,
                );
                unsafe { cleanup_all_locked(&mut st, false, "model stream timeout") };
                return;
            }
            let Some(ref mut req) = st.model_req else {
                unsafe { cleanup_all_locked(&mut st, false, "missing model_req") };
                return;
            };
            let Some(model_idx) = (unsafe { req.poll_ready_locked(spec.model_key) }) else {
                return;
            };

            // Resolve & pre-stream the companion's exact 12-byte look descriptor on the streaming-safe
            // main-thread window (`hook_every_frame_stream` calls `RVA_LOAD_LOOK(..., 0x22)` synchronously
            // on the main thread and returns the mutated/resolved 12-byte descriptor!).
            // Spawn only after the streaming thread confirms the resolved descriptor is loaded.
            if !look_checked {
                look_checked = true;
                pipework_look = spec
                    .outfit_id
                    .and_then(|oid| find_model_look_by_outfit(model_idx, oid))
                    .or_else(|| default_model_look(model_idx, 0));
                if let Some(l) = pipework_look {
                    if !has_look_loaded(model_idx, &l) {
                        st.look_response = crate::undress::queue_guest_look(model_idx, l);
                        // `look_wait_start_ms == 0` means still waiting for main-thread `RVA_LOAD_LOOK` to run.
                        look_wait_start_ms = 0;
                        st.phase = Phase::StreamingModel {
                            mode,
                            spawn_pos,
                            blip_id: existing_blip_id,
                            started_ms,
                            look_checked,
                            pipework_look,
                            look_wait_start_ms,
                        };
                        return;
                    }
                } else {
                    tracing::warn!(
                        "intimacy/bootycall: '{}' (model_idx={model_idx}) returned no valid look descriptor — aborting safely",
                        spec.display_name
                    );
                    crate::undress::request_toast(
                        &spec.display_name.to_uppercase(),
                        &format!("{} couldn't make it right now — try another listing.", spec.display_name),
                        4.5,
                    );
                    unsafe { cleanup_all_locked(&mut st, false, "no valid look descriptor") };
                    return;
                }
            } else if let Some(l) = pipework_look {
                if look_wait_start_ms == 0 {
                    // Waiting for `hook_every_frame_stream` to finish `RVA_LOAD_LOOK(..., 0x22)` on main thread.
                    if let Some((resolved, loaded_now)) = st.look_response.as_ref().and_then(|reply| reply.lock().ok()?.take()) {
                        st.look_response = None;
                        pipework_look = Some(resolved);
                        look_wait_start_ms = now_ms.max(1);
                        if !loaded_now {
                            st.phase = Phase::StreamingModel {
                                mode,
                                spawn_pos,
                                blip_id: existing_blip_id,
                                started_ms,
                                look_checked,
                                pipework_look,
                                look_wait_start_ms,
                            };
                            return;
                        }
                    } else {
                        return;
                    }
                } else if !has_look_loaded(model_idx, &l) {
                    return;
                }
            } else {
                unsafe { cleanup_all_locked(&mut st, false, "missing look descriptor") };
                return;
            }

            let mut final_spawn_pos = if mode == SpawnMode::PickupAtMandyHouse {
                probe_floor_stand_pos(spawn_pos.x, spawn_pos.y, spawn_pos.z).unwrap_or(spawn_pos)
            } else {
                spawn_pos
            };
            // Preserve the resolved descriptor while waiting on a busy doorway.
            st.phase = Phase::StreamingModel {
                mode, spawn_pos, blip_id: existing_blip_id, started_ms,
                look_checked, pipework_look, look_wait_start_ms: look_wait_start_ms.max(1),
            };
            // Keep the original pickup location outdoors. Indoors the existing
            // same-room rescue probe can verify a second clear arrival spot.
            if occupied.iter().any(|p| p.dist(final_spawn_pos) < 0.85) {
                if mode == SpawnMode::PickupAtMandyHouse { return; }
                let Some(open) = resolve_open_same_room_spot(ppos, get_interior_at_coords(ppos), occupied)
                    else { return };
                final_spawn_pos = open;
            }
            let yaw = (-(ppos.x - final_spawn_pos.x)).atan2(ppos.y - final_spawn_pos.y);
            let Some(mandy) = (unsafe { spawn_world_ped_stock_locked(model_idx, final_spawn_pos, yaw, pipework_look) }) else {
                tracing::warn!("intimacy/bootycall: spawn_world_ped_stock_locked failed (model_idx={model_idx})");
                unsafe { cleanup_all_locked(&mut st, false, "ped spawn failed") };
                return;
            };
            let Some(mandy_handle) = entity_handle(mandy) else {
                tracing::warn!("intimacy/bootycall: spawned '{}' @ {mandy:#x} missing entity handle", spec.display_name);
                unsafe { cleanup_all_locked(&mut st, false, "spawned ped missing handle") };
                return;
            };

            let named_ok = if spec.prompt_name_hash != 0 {
                unsafe { set_ped_prompt_name_hash_locked(mandy, spec.prompt_name_hash) }
            } else {
                false
            };
            if let Some(male_prof) = spec.male_nude_profile {
                crate::undress::register_ped_male_nude_profile(mandy, male_prof);
                crate::undress::request_preload_male_files(mandy);
            } else {
                crate::undress::register_companion_profile(
                    mandy, spec.nude_profile, spec.model_key, spec.outfit_id,
                );
                crate::undress::request_preload_mandy_files(mandy);
            }
            crate::undress::log_worn_summary("companion spawn", mandy);
            crate::strangers::on_companion_spawned(mandy, &spec);
            let (rel_before, rel_after, block_ok) = unsafe { configure_companion_ped_locked(mandy, true) };

            let blip_id = match mode {
                SpawnMode::PickupAtMandyHouse if existing_blip_id != 0 => existing_blip_id,
                SpawnMode::PickupAtMandyHouse => unsafe {
                    create_companion_pickup_blip_locked(spawn_pos, spec.display_name, st.focused)
                },
                SpawnMode::WalkUpAtJasonsCrib => unsafe {
                    create_native_blip_at_coords_locked(
                        spawn_pos,
                        BLIP_STYLE_OBJECTIVE,
                        BLIP_SPRITE_PARTNER,
                        spec.display_name,
                    )
                },
            };
            tracing::info!(
                "intimacy/bootycall: spawned '{}' @ {mandy:#x} (handle={mandy_handle:#x}, model={:#018x}) pos=({:.2},{:.2},{:.2}) mode={mode:?} blip_id={blip_id} look={} named={named_ok} rel=0x{rel_before:08X}->0x{rel_after:08X} block_ev={block_ok}",
                spec.display_name,
                spec.model_key,
                spawn_pos.x,
                spawn_pos.y,
                spawn_pos.z,
                pipework_look.is_some(),
            );

            match mode {
                SpawnMode::PickupAtMandyHouse => {
                    if existing_blip_id == 0 {
                        let obj_pron = if spec.is_male() { "him" } else { "her" };
                        crate::undress::request_toast(
                            &spec.display_name.to_uppercase(),
                            &format!(
                                "{} is waiting outside {} — go pick {obj_pron} up.",
                                spec.display_name, spec.pickup_area_name
                            ),
                            5.0,
                        );
                    }
                    st.phase = Phase::PickupWait {
                        mandy,
                        mandy_handle,
                        blip_id,
                        started_ms: now_ms,
                        last_blip_ms: now_ms,
                    };
                }
                SpawnMode::WalkUpAtJasonsCrib => {
                    let (group, rel_before) = unsafe { join_player_group_locked(player, mandy, "WalkUpAtJasonsCrib") };
                    record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                    st.interior_spawn_guard = if st.apt_exit_door.is_some() {
                        Some((final_spawn_pos, now_ms))
                    } else {
                        None
                    };
                    tracing::info!(
                        "intimacy/bootycall: WalkUpAtJasonsCrib ready for '{}' (player=({:.1},{:.1},{:.1}), dist={:.1}m)",
                        spec.display_name,
                        ppos.x,
                        ppos.y,
                        ppos.z,
                        ppos.dist(spawn_pos),
                    );
                    let subj_pron = if spec.is_male() { "he's" } else { "she's" };
                    let arrival_msg = if spec.is_paying_client {
                        let req = spec
                            .client_request_kind
                            .map_or("VIP Incall", |k| k.short_label());
                        format!(
                            "{} just got to your place for {} (+${})!",
                            spec.display_name, req, spec.rate_usd
                        )
                    } else if st.apt_exit_door.is_some() {
                        format!("{} just got to your place — {subj_pron} heading in.", spec.display_name)
                    } else {
                        format!("{} just pulled up outside your place — {subj_pron} heading over.", spec.display_name)
                    };
                    crate::undress::request_toast(&spec.display_name.to_uppercase(), &arrival_msg, 5.0);
                    st.phase = Phase::Following {
                        mandy,
                        mandy_handle,
                        blip_id,
                        crib_blip_id: 0,
                        group,
                        last_blip_ms: now_ms,
                        last_log_ms: now_ms,
                    };
                }
            }
        }

        Phase::PickupWait { mandy, mandy_handle, blip_id, started_ms, mut last_blip_ms } => {
            if !is_tracked_companion(mandy, mandy_handle, spec.model_key) || is_ped_dead_or_dying(mandy) {
                unsafe { cleanup_all_locked(&mut st, false, "companion dead or despawned during pickup") };
                return;
            }
            let Some(mpos) = entity_world_pos(mandy) else { return };
            let dist = ppos.dist(mpos);
            if dist > 5000.0 || now_ms.saturating_sub(started_ms) > PICKUP_TIMEOUT_MS {
                unsafe { cleanup_all_locked(&mut st, true, "pickup abandoned or expired") };
                return;
            }
            if blip_id != 0 && now_ms.saturating_sub(last_blip_ms) >= 500 {
                unsafe { set_native_blip_coords_locked(blip_id, mpos) };
                last_blip_ms = now_ms;
            }
            if dist <= PICKUP_ENGAGE_DIST_M {
                unsafe {
                    if st.focused {
                        clear_native_blip_route_locked();
                        set_native_gps_blip_locked(0);
                    }
                }
                let at_safe_now = is_in_any_safehouse_live(ppos);
                let crib_blip_id = if spec.is_paying_client && at_safe_now {
                    0
                } else {
                    let (gps_label, gps_pos) = nearest_safehouse_for_gps(ppos, st.owner_protagonist);
                    unsafe {
                        let id = create_native_blip_at_coords_locked(
                            gps_pos,
                            BLIP_STYLE_OBJECTIVE,
                            0,
                            gps_label,
                        );
                        if st.focused && id != 0 {
                            add_native_blip_modifier_locked(id, BLIP_MODIFIER_GPS_WAYPOINT);
                            set_native_gps_blip_locked(id);
                            let _ = set_native_blip_route_locked(id);
                        }
                        id
                    }
                };
                let (group, rel_before) = unsafe { join_player_group_locked(player, mandy, "PickupEngage") };
                record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                let arrive_msg = if spec.is_paying_client {
                    let req = spec
                        .client_request_kind
                        .map_or("VIP Incall", |k| k.short_label());
                    if at_safe_now {
                        format!(
                            "{} is here at your place for {} (+${})!",
                            spec.display_name, req, spec.rate_usd
                        )
                    } else {
                        format!(
                            "{} met you outside — bring him inside your apartment for {} (+${})!",
                            spec.display_name, req, spec.rate_usd
                        )
                    }
                } else {
                    let obj_pron = if spec.is_male() { "him" } else { "her" };
                    format!("{} is coming with you — take {obj_pron} back to your place.", spec.display_name)
                };
                crate::undress::request_toast(&spec.display_name.to_uppercase(), &arrive_msg, 5.0);
                tracing::info!("intimacy/bootycall: Jason arrived for '{}' pickup (dist={dist:.1}m) -> Following", spec.display_name);
                st.phase = Phase::Following {
                    mandy,
                    mandy_handle,
                    blip_id,
                    crib_blip_id,
                    group,
                    last_blip_ms: now_ms,
                    last_log_ms: now_ms,
                };
            } else {
                st.phase = Phase::PickupWait { mandy, mandy_handle, blip_id, started_ms, last_blip_ms };
            }
        }

        Phase::Following {
            mandy,
            mandy_handle,
            blip_id,
            mut crib_blip_id,
            mut group,
            mut last_blip_ms,
            mut last_log_ms,
        } => {
            if !is_tracked_companion(mandy, mandy_handle, spec.model_key) {
                unsafe { cleanup_all_locked(&mut st, false, "companion despawned while following") };
                return;
            }
            if is_ped_dead_or_dying(mandy) {
                unsafe { cleanup_all_locked(&mut st, false, "companion died while following") };
                return;
            }
            let Some(mut mpos) = entity_world_pos(mandy) else { return };
            let mut dist = ppos.dist(mpos);
            if dist > ABANDON_FOLLOW_DIST_M {
                crate::undress::request_toast(
                    &spec.display_name.to_uppercase(),
                    &format!("You left {} behind.", spec.display_name),
                    4.0,
                );
                unsafe { cleanup_all_locked(&mut st, true, "left companion > 450m behind") };
                return;
            }

            let jason_veh = ped_current_vehicle(player);
            let mandy_veh = ped_current_vehicle(mandy);
            let phone_open = crate::rva::is_cellphone_active();
            let modal_open = crate::native_ui::is_modal_open();
            let scene_active = crate::is_scene_active();
            let at_safehouse = is_in_any_safehouse_live(ppos);
            let apt_activity_busy = spec.is_paying_client
                && (crate::escort::is_active_dance_or_solicit_fast()
                    || crate::strip_club::is_lap_dancing_fast());
            let apt_pole_or_lap_prompts = spec.is_paying_client
                && (crate::escort::is_near_pole_fast() || apt_activity_busy);

            // Rejoin paying client into Lucia's native `CPedGroup` cleanly after an apartment
            // pole show or couch lap dance finishes and position unlocks have drained.
            if st.pending_rejoin_after_apt_activity
                && !apt_activity_busy
                && !crate::undress::has_pending_entity_cmds()
            {
                st.pending_rejoin_after_apt_activity = false;
                let (new_group, rel_before) =
                    unsafe { join_player_group_locked(player, mandy, "rejoin_after_apt_activity") };
                group = new_group;
                record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                st.flee_sample_ms = 0;
            }

            // Interior stuck-spawn auto-rescue: if a companion spawned inside an apartment/hotel
            // foyer and hasn't moved > 0.75m after 4.5s while still > 4.5m from the player (pinned
            // behind a locked door or doorframe), relocate them cleanly to an unobstructed same-room spot.
            if let Some((sp_pos, sp_ms)) = st.interior_spawn_guard {
                if mpos.dist_2d(sp_pos) > 1.2 || dist <= 4.5 {
                    st.interior_spawn_guard = None;
                } else if !scene_active
                    && !apt_activity_busy
                    && jason_veh.is_none()
                    && mandy_veh.is_none()
                    && now_ms.saturating_sub(sp_ms) >= 4_500
                {
                    st.interior_spawn_guard = None;
                    let player_int = get_interior_at_coords(ppos);
                    if let Some(open_pos) = resolve_open_same_room_spot(ppos, player_int, occupied) {
                        let yaw = (-(ppos.x - open_pos.x)).atan2(ppos.y - open_pos.y);
                        unsafe {
                            let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
                            set_entity_coords_locked(mandy, open_pos, yaw);
                        }
                        let (new_group, rel_before) =
                            unsafe { join_player_group_locked(player, mandy, "interior_stuck_rescue") };
                        group = new_group;
                        record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                        mpos = open_pos;
                        dist = ppos.dist(mpos);
                        st.flee_sample_ms = now_ms;
                        st.flee_sample_ppos = ppos;
                        st.flee_sample_mpos = open_pos;
                        st.flee_sample_dist = dist;
                        tracing::info!(
                            "intimacy/bootycall: rescued stuck interior companion '{}' from ({:.2},{:.2},{:.2}) -> open same-room spot ({:.2},{:.2},{:.2}) (dist={:.1}m)",
                            spec.display_name,
                            sp_pos.x,
                            sp_pos.y,
                            sp_pos.z,
                            open_pos.x,
                            open_pos.y,
                            open_pos.z,
                            dist
                        );
                    }
                }
            }

            // Multi-floor & high-rise elevator catch-up: when the player enters a multi-floor
            // apartment/hotel/penthouse interior on foot and the companion is stranded downstairs
            // or outside for >= 4s, bring them cleanly to the floor's verified entrance doorway/foyer.
            if jason_veh.is_none() && !scene_active && !apt_activity_busy && at_safehouse && !is_near_key_lento_crib(ppos) {
                let player_int = get_interior_at_coords(ppos);
                if player_int > 0 {
                    let mandy_int = get_interior_at_coords(mpos);
                    let dz = (ppos.z - mpos.z).abs();
                    let stranded = (mandy_veh.is_some() && dz > 6.0)
                        || (mandy_veh.is_none() && (dz > 3.5 || (mandy_int != player_int && dist > 14.0)));
                    if stranded {
                        if st.floor_mismatch_since_ms == 0 {
                            st.floor_mismatch_since_ms = now_ms.max(1);
                        } else if now_ms.saturating_sub(st.floor_mismatch_since_ms) >= ELEVATOR_CATCHUP_DELAY_MS {
                            if let Some((entry_pos, exit_door)) = resolve_interior_entry_point(ppos, player_int) {
                                let yaw = (-(ppos.x - entry_pos.x)).atan2(ppos.y - entry_pos.y);
                                unsafe {
                                    let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
                                    set_entity_coords_locked(mandy, entry_pos, yaw);
                                }
                                // Let native `CPedGroup` formation AI walk them smoothly to the player
                                // (combining `task_follow_nav_mesh_to_coord` + `join_player_group` stalled movement).
                                let (new_group, rel_before) =
                                    unsafe { join_player_group_locked(player, mandy, "elevator_catchup") };
                                group = new_group;
                                record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                                st.apt_exit_door = exit_door;
                                st.floor_mismatch_since_ms = 0;
                                st.flee_sample_ms = now_ms;
                                st.flee_sample_ppos = ppos;
                                st.flee_sample_mpos = entry_pos;
                                mpos = entry_pos;
                                dist = ppos.dist(mpos);
                                st.flee_sample_dist = dist;
                                tracing::info!(
                                    "intimacy/bootycall: multi-floor catch-up brought '{}' to floor doorway/foyer ({:.2},{:.2},{:.2}) in interior={player_int}",
                                    spec.display_name,
                                    entry_pos.x,
                                    entry_pos.y,
                                    entry_pos.z
                                );
                            } else {
                                // Retry after another full window if interior geometry is still streaming.
                                st.floor_mismatch_since_ms = now_ms.max(1);
                            }
                        }
                    } else {
                        st.floor_mismatch_since_ms = 0;
                    }
                } else {
                    st.floor_mismatch_since_ms = 0;
                }
            } else {
                st.floor_mismatch_since_ms = 0;
            }

            // Anti-flee recovery guard (defense-in-depth behind `REL_PLAYER_ALLY` + `BlockNonTemporaryEvents`):
            // if anything ever causes a companion to bolt away from the player (even if the player chases
            // them), cancel stray tasks and re-apply native companion setup + `CPedGroup`.
            if jason_veh.is_none() && mandy_veh.is_none() && !scene_active && !apt_activity_busy {
                if st.flee_sample_ms == 0 {
                    st.flee_sample_ms = now_ms.max(1);
                    st.flee_sample_ppos = ppos;
                    st.flee_sample_mpos = mpos;
                    st.flee_sample_dist = dist;
                } else if now_ms.saturating_sub(st.flee_sample_ms) >= 1_500 {
                    let (is_fleeing, away_m) = is_companion_fleeing_away(
                        st.flee_sample_ppos,
                        st.flee_sample_mpos,
                        ppos,
                        mpos,
                        at_safehouse,
                    );
                    let cooldown_ms = if at_safehouse { 2_500 } else { 3_500 };
                    if is_fleeing && now_ms.saturating_sub(st.last_flee_recover_ms) >= cooldown_ms {
                        unsafe {
                            let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
                        }
                        let (new_group, rel_before) =
                            unsafe { join_player_group_locked(player, mandy, "anti_flee_recover") };
                        group = new_group;
                        record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                        st.last_flee_recover_ms = now_ms;
                        tracing::info!(
                            "intimacy/bootycall: cancelled stray flee/drift on '{}' (dist {:.1}m -> {:.1}m, away={:.1}m, at_safehouse={at_safehouse}) -> rejoined CPedGroup",
                            spec.display_name,
                            st.flee_sample_dist,
                            dist,
                            away_m,
                        );
                    }
                    st.flee_sample_ms = now_ms.max(1);
                    st.flee_sample_ppos = ppos;
                    st.flee_sample_mpos = mpos;
                    st.flee_sample_dist = dist;
                }
            } else {
                st.flee_sample_ms = 0;
            }

            if now_ms.saturating_sub(last_log_ms) >= 5000 {
                last_log_ms = now_ms;
                let mut in_group = group.is_some_and(|g| unsafe { is_ped_in_group_of_locked(mandy, &g, false) });
                // Self-heal if the Xbox title ever dropped group membership after a vehicle/physics event.
                if !in_group && !scene_active && !apt_activity_busy {
                    let (new_group, rel_before) =
                        unsafe { join_player_group_locked(player, mandy, "rejoin_follow") };
                    group = new_group;
                    record_recruited_ped(&mut st.recruited_history, mandy, rel_before);
                    in_group = group.is_some_and(|g| unsafe { is_ped_in_group_of_locked(mandy, &g, false) });
                }
                tracing::info!(
                    "intimacy/bootycall: Following '{}' pos=({:.1},{:.1},{:.1}) player=({:.1},{:.1},{:.1}) dist={:.1}m in_safe={at_safehouse} in_group={in_group} jveh={} mveh={} phone_open={phone_open} modal_open={modal_open}",
                    spec.display_name,
                    mpos.x,
                    mpos.y,
                    mpos.z,
                    ppos.x,
                    ppos.y,
                    ppos.z,
                    dist,
                    jason_veh.is_some(),
                    mandy_veh.is_some(),
                );
            }

            if blip_id != 0 && now_ms.saturating_sub(last_blip_ms) >= 250 {
                unsafe { set_native_blip_coords_locked(blip_id, mpos) };
                last_blip_ms = now_ms;
            }

            if at_safehouse && crib_blip_id != 0 {
                unsafe {
                    if st.focused {
                        clear_native_blip_route_locked();
                        set_native_gps_blip_locked(0);
                    }
                    remove_native_blip_locked(crib_blip_id);
                }
                crib_blip_id = 0;
            }

            if !st.focused {
                st.phase = Phase::Following {
                    mandy, mandy_handle, blip_id, crib_blip_id, group, last_blip_ms, last_log_ms,
                };
                return;
            }
            let actions_allowed = allow_partner_actions(partner_prompts_enabled(), Some(spec.model_key));
            let group_nearby = actions_allowed && !other_guests.is_empty()
                && !phone_open && !modal_open && !scene_active && jason_veh.is_none()
                && SceneGuests::from_followers(
                    player, ppos, st.owner_protagonist == ActiveProtagonist::Lucia, st, other_guests,
                ).is_some();
            let show_base_crib_prompts = actions_allowed && should_show_crib_prompts_at(
                at_safehouse || group_nearby,
                ppos,
                mpos,
                jason_veh.is_some(),
                mandy_veh.is_some(),
                phone_open,
                modal_open,
                scene_active,
            );
            let can_scan_context = !phone_open
                && !modal_open
                && !scene_active
                && !apt_pole_or_lap_prompts
                && ((jason_veh.is_some() && jason_veh == mandy_veh)
                    || (jason_veh.is_none() && mandy_veh.is_none() && dist <= CRIB_PROMPT_DIST_M));

            if can_scan_context {
                let kb = crate::keybinds::current();
                let (primary_bind, secondary_bind) = if crate::is_kbm_input_active() {
                    (
                        crate::keybinds::crib_kb_to_icon_pad(kb.get(crate::keybinds::Action::SpendTime))
                            .unwrap_or(crate::keybinds::PadBind::NONE),
                        crate::keybinds::crib_kb_to_icon_pad(kb.get(crate::keybinds::Action::SendHome))
                            .unwrap_or(crate::keybinds::PadBind::NONE),
                    )
                } else {
                    (
                        kb.get_pad(crate::keybinds::PadAction::SpendTime),
                        kb.get_pad(crate::keybinds::PadAction::SendHome),
                    )
                };
                let s_dismiss_lbl = format!("Send {} Home", spec.display_name);
                let on_foot_near = jason_veh.is_none() && mandy_veh.is_none() && dist <= CRIB_PROMPT_DIST_M;
                let player_yaw = crate::rva::entity_yaw(player);
                let target = if actions_allowed {
                    crate::furniture::scan_context_targets(
                        player,
                        mandy,
                        ppos,
                        player_yaw,
                        mpos,
                        at_safehouse,
                        jason_veh,
                        mandy_veh,
                        now_ms,
                    )
                } else {
                    if FURNITURE_PROMPT_VISIBLE.load(Ordering::Acquire) {
                        crate::furniture::clear_active_target();
                    }
                    None
                };
                let pair_ff = st.owner_protagonist == ActiveProtagonist::Lucia && !spec.is_male();
                let target = target.filter(|(prim, _)| !pair_ff || prim.kind == crate::furniture_catalog::FurnitureKind::Bed);
                let show_onfoot = crate::is_kbm_input_active() || crate::lt_interact_held();
                if let Some((prim, sec)) = target {
                    if prim.kind.is_car() || show_onfoot {
                        let show_dismiss = on_foot_near && !prim.kind.is_car();
                        CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                        DISMISS_PROMPT_VISIBLE.store(show_dismiss, Ordering::Release);
                        FURNITURE_PROMPT_VISIBLE.store(true, Ordering::Release);
                        let p_lbl = format!("Use {} with {}", prim.kind.prompt_noun(), spec.display_name);
                        let s_lbl = sec.map(|t| format!("Use {} with {}", t.kind.prompt_noun(), spec.display_name));
                        let dismiss_arg = show_dismiss.then_some((s_dismiss_lbl.as_str(), secondary_bind));
                        crate::prompt::set_furniture_prompts(Some(&p_lbl), s_lbl.as_deref(), prim.kind.is_car(), dismiss_arg);
                    } else {
                        CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                        DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                        FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                        if !crate::fappages::wants_book_prompt() {
                            crate::prompt::hide_all();
                        }
                    }
                } else if show_base_crib_prompts && show_onfoot {
                    FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                    CRIB_PROMPTS_VISIBLE.store(true, Ordering::Release);
                    DISMISS_PROMPT_VISIBLE.store(true, Ordering::Release);
                    let p_lbl = if group_nearby {
                        "Spend Time (Pair / Trio)".to_string()
                    } else if spec.is_paying_client {
                        format!("Entertain {} (Dance / VIP)", spec.display_name)
                    } else {
                        format!("Spend Time With {}", spec.display_name)
                    };
                    crate::prompt::set_prompts_with_binds(
                        Some(&p_lbl),
                        primary_bind,
                        Some(&s_dismiss_lbl),
                        secondary_bind,
                    );
                } else if on_foot_near && show_onfoot {
                    // Outdoors (or after finishing a truck-bed / car / wall scene) — always keep
                    // native "Send <Name> Home" available so the player can dismiss their date anywhere!
                    FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                    CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                    DISMISS_PROMPT_VISIBLE.store(true, Ordering::Release);
                    crate::prompt::set_prompts_with_binds(
                        None,
                        primary_bind,
                        Some(&s_dismiss_lbl),
                        secondary_bind,
                    );
                } else {
                    CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                    DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                    FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                    if !crate::fappages::wants_book_prompt() {
                        crate::prompt::hide_all();
                    }
                }
            } else {
                CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
                DISMISS_PROMPT_VISIBLE.store(false, Ordering::Release);
                FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
                crate::furniture::clear_active_target();
                if !crate::fappages::wants_book_prompt() {
                    crate::prompt::hide_all();
                }
            }

            st.phase = Phase::Following {
                mandy,
                mandy_handle,
                blip_id,
                crib_blip_id,
                group,
                last_blip_ms,
                last_log_ms,
            };
        }

        Phase::InScene { mandy, mandy_handle, .. } => {
            crate::prompt::hide_all();
            CRIB_PROMPTS_VISIBLE.store(false, Ordering::Release);
            FURNITURE_PROMPT_VISIBLE.store(false, Ordering::Release);
            crate::furniture::clear_active_target();
            if !is_tracked_companion(mandy, mandy_handle, spec.model_key) {
                unsafe { cleanup_all_locked(&mut st, false, "companion despawned during scene") };
            }
        }

        Phase::Dismissing {
            mandy,
            mandy_handle,
            started_ms,
            nav_target,
            despawn_at_target,
            mut wandering,
            mut last_task_ms,
        } => {
            if !is_tracked_companion(mandy, mandy_handle, spec.model_key) {
                unsafe { cleanup_all_locked(&mut st, false, "companion already despawned during dismissal") };
                return;
            }
            let Some(mpos) = entity_world_pos(mandy) else { return };
            let dist = ppos.dist(mpos);
            let max_ms = if despawn_at_target { INTERIOR_DISMISS_MAX_MS } else { DISMISS_MAX_MS };
            if dist >= DISMISS_DESPAWN_DIST_M || now_ms.saturating_sub(started_ms) >= max_ms {
                unsafe { cleanup_all_locked(&mut st, true, "dismissal walk complete") };
                return;
            }
            if despawn_at_target {
                let elapsed = now_ms.saturating_sub(started_ms);
                let reached_door = nav_target.map_or(true, |t| mpos.dist_2d(t) <= 1.8);
                let move_active = is_ped_task_active(mandy, TASK_ID_CONTROL_MOVEMENT);
                if (reached_door && elapsed >= 1_500) || (!move_active && now_ms.saturating_sub(last_task_ms) >= 3_500) {
                    tracing::info!(
                        "intimacy/bootycall: '{}' reached apartment exit door (dist={dist:.1}m) -> clean despawn",
                        spec.display_name
                    );
                    unsafe { cleanup_all_locked(&mut st, true, "companion exited apartment door") };
                    return;
                }
                st.phase = Phase::Dismissing {
                    mandy,
                    mandy_handle,
                    started_ms,
                    nav_target,
                    despawn_at_target,
                    wandering,
                    last_task_ms,
                };
                return;
            }
            // Verify the ped is truly out of `player`'s `CPedGroup` on every dismissal tick
            // (even when `wandering == true`), retrying if an earlier removal was ignored while
            // seated or transitioning.
            if ped_current_vehicle(mandy).is_none() {
                if let Some(pg) = unsafe { resolve_player_group_locked(player).0 } {
                    if unsafe { is_ped_in_group_of_locked(mandy, &pg, false) } {
                        let orig_rel = lookup_recruited_orig_rel(&st.recruited_history, mandy, mandy_handle);
                        unsafe {
                            let _ = release_ped_from_player_group_locked(
                                mandy,
                                Some(pg),
                                Some(orig_rel),
                                true,
                                "dismiss_retry",
                            );
                            if wandering {
                                let _ = task_wander_standard_locked(mandy, DEFAULT_NAVMESH_FINAL_HEADING, 0);
                            }
                        }
                    }
                }
            }
            if !wandering {
                if ped_current_vehicle(mandy).is_some() {
                    st.phase = Phase::Dismissing {
                        mandy,
                        mandy_handle,
                        started_ms,
                        nav_target,
                        despawn_at_target,
                        wandering,
                        last_task_ms,
                    };
                    return;
                }
                let reached_road = nav_target.map_or(true, |t| mpos.dist_2d(t) <= 4.5);
                let move_active = is_ped_task_active(mandy, TASK_ID_CONTROL_MOVEMENT);
                if reached_road || (!move_active && now_ms.saturating_sub(last_task_ms) >= 1500) {
                    unsafe {
                        let _ = clear_ped_tasks_real_locked(mandy);
                        let _ = task_wander_standard_locked(mandy, DEFAULT_NAVMESH_FINAL_HEADING, 0);
                    }
                    wandering = true;
                    last_task_ms = now_ms;
                    tracing::info!(
                        "intimacy/bootycall: '{}' reached street / finished nav exit (dist={dist:.1}m) -> TASK_WANDER_STANDARD",
                        spec.display_name
                    );
                }
            }
            st.phase = Phase::Dismissing {
                mandy,
                mandy_handle,
                started_ms,
                nav_target,
                despawn_at_target,
                wandering,
                last_task_ms,
            };
        }
    }
}

fn start_dismissal_locked(
    st: &mut BootycallState,
    mandy: usize,
    mandy_handle: u32,
    group: Option<GroupId16>,
    ppos: Vec3,
    now_ms: u64,
) {
    let spec = st.active_spec;
    if !is_tracked_companion(mandy, mandy_handle, spec.model_key) {
        unsafe { cleanup_all_locked(st, false, "dismissed dead/missing companion") };
        return;
    }
    ACTIVE_MANDY_PED.store(0, Ordering::Release);
    ACTIVE_MANDY_HANDLE.store(0, Ordering::Release);
    ACTIVE_PAYING_CLIENT.store(false, Ordering::Release);
    crate::undress::set_protected_companion_ped(0);
    let orig_rel = lookup_recruited_orig_rel(&st.recruited_history, mandy, mandy_handle);
    unsafe {
        leave_player_group_locked(
            mandy,
            mandy_handle,
            spec.model_key,
            group,
            Some(orig_rel),
            false,
            "dismiss",
        );
    }

    let at_key_lento_crib = ppos.dist_2d(JASON_CRIB_CENTER) <= 45.0;
    let at_safehouse_interior = !at_key_lento_crib && is_in_any_safehouse_live(ppos);
    let player_int = if at_safehouse_interior { get_interior_at_coords(ppos) } else { 0 };
    let (nav_target, despawn_at_target, wandering) = unsafe {
        if let Some(mveh) = ped_current_vehicle(mandy) {
            let _ = task_leave_vehicle_locked(mandy, mveh, 0);
            (None, false, false)
        } else if at_key_lento_crib {
            let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
            let _ = task_follow_nav_mesh_to_coord_locked(
                mandy,
                JASON_CRIB_DISMISS_STREET,
                1.15,
                -1,
                1.5,
                DEFAULT_NAVMESH_FINAL_HEADING,
            );
            (Some(JASON_CRIB_DISMISS_STREET), false, false)
        } else if player_int > 0 {
            let exit_door = st
                .apt_exit_door
                .or_else(|| resolve_interior_entry_point(ppos, player_int).map(|(entry, door)| door.unwrap_or(entry)));
            let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
            if let Some(door) = exit_door {
                let _ = task_follow_nav_mesh_to_coord_locked(
                    mandy,
                    door,
                    1.15,
                    -1,
                    1.2,
                    DEFAULT_NAVMESH_FINAL_HEADING,
                );
            }
            (exit_door, true, false)
        } else {
            let _ = clear_ped_tasks_primary_locked(mandy, true, true, true, true);
            let _ = task_wander_standard_locked(mandy, DEFAULT_NAVMESH_FINAL_HEADING, 0);
            (None, false, true)
        }
    };
    let mut paid_usd: i64 = 0;
    if !spec.is_paying_client && spec.rate_usd > 0 && !st.paid {
        st.paid = true;
        if let Some(res) = unsafe { crate::rva::remove_player_cash_locked(spec.rate_usd) } {
            let tx_accepted = res.deducted_usd > 0
                && ((res.op_id != 0 && res.op_id != u32::MAX) || res.after_immediate.sp_96f2 < res.before.sp_96f2);
            if tx_accepted {
                paid_usd = res.deducted_usd;
                st.pending_cash_verify = Some(PendingCashVerify {
                    companion_name: spec.display_name,
                    deducted_usd: res.deducted_usd,
                    op_id: res.op_id,
                    before: res.before,
                    verify_at_ms: now_ms.saturating_add(400),
                });
                HAS_SCRIPT_WORK.store(true, Ordering::Release);
            } else if res.deducted_usd > 0 {
                tracing::warn!(
                    "intimacy[cash]: RemoveItemAutoResolve returned invalid op_id=0x{:08X} for '{}' (${}) without immediate balance drop",
                    res.op_id,
                    spec.display_name,
                    res.deducted_usd
                );
            }
        }
    }

    let subj_pron = if spec.is_male() { "he's" } else { "she's" };
    let obj_pron = if spec.is_male() { "him" } else { "her" };
    let toast_body = if spec.is_paying_client {
        if st.client_paid_base {
            format!(
                "{} headed out happy — open Fappages anytime to take another client.",
                spec.display_name
            )
        } else {
            format!(
                "{} headed home. Open Fappages anytime to take another client.",
                spec.display_name
            )
        }
    } else if paid_usd > 0 {
        format!(
            "Paid {} ${} — {subj_pron} heading home. Hit {obj_pron} up again anytime.",
            spec.display_name, paid_usd
        )
    } else {
        format!("{} is heading home. Hit {obj_pron} up again anytime.", spec.display_name)
    };
    crate::undress::request_toast(&spec.display_name.to_uppercase(), &toast_body, 4.0);
    st.phase = Phase::Dismissing {
        mandy,
        mandy_handle,
        started_ms: now_ms,
        nav_target,
        despawn_at_target,
        wandering,
        last_task_ms: now_ms,
    };
    tracing::info!(
        "intimacy/bootycall: dismissing '{}' @ {mandy:#x} (nav_target={nav_target:?}, despawn_at_target={despawn_at_target}, wandering={wandering})",
        spec.display_name
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fappages_then_pester_keeps_both_and_restores_the_paid_guest() {
        let mut guests = Guests::new();
        let paid = crate::fappages::FAPPAGES_ADS[0].to_companion_spec(0);
        let date = crate::pester::PESTER_PROFILES[0].to_companion_spec(0);
        assert!(guests.accept(paid));
        guests.current.active_spec = guests.current.pending_spec.take().unwrap();
        guests.current.pending_start = false;
        guests.current.phase = Phase::Following {
            mandy: 10, mandy_handle: 100, blip_id: 1, crib_blip_id: 2,
            group: None, last_blip_ms: 1, last_log_ms: 1,
        };
        assert!(guests.accept(date));
        assert!(!guests.accept(paid));
        assert!(!guests.accept(date));
        assert_eq!(guests.others.len(), 1);
        assert_eq!(guests.others[0].phase.tracked_mandy(), Some((10, 100)));
        assert!(!guests.others[0].focused);
        assert_eq!(guests.current.pending_spec.unwrap().rate_usd, 0);
        guests.current = BootycallState::new();
        guests.promote();
        assert!(guests.current.focused);
        assert_eq!(guests.current.active_spec.rate_usd, paid.rate_usd);
        assert!(paid.rate_usd > 0 && !guests.current.paid);
        assert_eq!(guests.current.phase.tracked_mandy(), Some((10, 100)));
        assert!(guests.others.is_empty());
    }

    #[test]
    fn three_rapid_invites_remain_distinct_before_streaming() {
        let mut g = Guests::new();
        for i in 0..3 {
            assert!(g.accept(crate::pester::PESTER_PROFILES[i].to_companion_spec(i)));
        }
        assert_eq!(g.others.len(), 2);
        assert!(g.others.iter().all(|s| s.pending_start && !s.focused));
        assert_eq!(g.current.pending_spec.unwrap().display_name, crate::pester::PESTER_PROFILES[2].display_name);
    }

    #[test]
    fn pair_confirmation_is_bound_to_the_guest_and_handle_generation() {
        let guest = GuestId { ped: 10, handle: 0x10007, key: 42, male: false, name: "Valeria" };
        let target = crate::choice::Target::identify(guest.handle, false, Some((guest.name, guest.male))).unwrap();
        assert!(guest.matches_dialog(10, target));
        assert!(!guest.matches_dialog(11, target));
        assert!(!guest.matches_dialog(10, crate::choice::Target { handle: 0x20007, ..target }));
    }

    #[test]
    fn guest_controls_preserve_quick_start_and_spend_time() {
        use crate::native_ui::KitchenChoice::{Bikini as Pair, Decline, Nude as Trio};
        use GuestAction::{Cancel, PairMenu, Start};
        for origin in [GuestStart::Bed, GuestStart::SpendTime] {
            assert_eq!(origin.action(Decline), Cancel);
            assert_eq!(origin.action(Pair), PairMenu);
            assert_eq!(origin.action(Trio), Start { trio: true, keep_outfit: false });
        }
        for keep_outfit in [false, true] {
            let quick = GuestStart::Quick { keep_outfit };
            assert_eq!(quick.action(Decline), Cancel);
            assert_eq!(quick.action(Pair), Start { trio: false, keep_outfit });
            assert_eq!(quick.action(Trio), Start { trio: true, keep_outfit });
        }
    }

    #[test]
    fn trio_selection_requires_matching_rigs() {
        assert_eq!(trio_anchor(false, false, false), Some("trio_mff"));
        assert_eq!(trio_anchor(true, true, true), Some("trio_mmf"));
        assert_eq!(trio_anchor(true, false, false), Some("trio_fff"));
        assert_eq!(trio_anchor(false, true, true), None);
        assert_eq!(trio_anchor(true, false, true), None);
    }

    #[test]
    fn recruited_history_tracks_orig_rel_and_dedups_with_cap() {
        let mut h: Vec<(usize, u32, u32)> = Vec::new();
        h.push((0x1000, 10, 0x1111_2222));
        h.push((0x2000, 20, 0x3333_4444));
        assert_eq!(lookup_recruited_orig_rel(&h, 0x1000, 10), Some(0x1111_2222));
        assert_eq!(lookup_recruited_orig_rel(&h, 0x2000, 20), Some(0x3333_4444));
        assert_eq!(lookup_recruited_orig_rel(&h, 0x1000, 99), None);
        assert_eq!(lookup_recruited_orig_rel(&h, 0x1000, 0), Some(0x1111_2222));
    }

    #[test]
    fn safehouse_detection_covers_jasons_key_lento_crib_and_excludes_mandy_house() {
        assert!(is_in_jasons_key_lento_safehouse(JASON_CRIB_CENTER));
        assert!(is_in_any_safehouse(JASON_CRIB_CENTER));
        assert!(is_in_any_safehouse(JASON_CRIB_EAST_DRIVEWAY));
        assert!(!is_in_any_safehouse(MANDY_HOUSE_PICKUP_POS));
        assert!(!is_in_jasons_key_lento_safehouse(MANDY_HOUSE_PICKUP_POS));
    }

    #[test]
    fn mode_selection_switches_cleanly_at_80m() {
        assert_eq!(select_spawn_mode(JASON_CRIB_CENTER), SpawnMode::WalkUpAtJasonsCrib);
        assert_eq!(select_spawn_mode(JASON_CRIB_EAST_DRIVEWAY), SpawnMode::WalkUpAtJasonsCrib);
        assert_eq!(select_spawn_mode(MANDY_HOUSE_PICKUP_POS), SpawnMode::PickupAtMandyHouse);
        assert_eq!(select_spawn_mode(Vec3::new(0.0, 0.0, 5.0)), SpawnMode::PickupAtMandyHouse);
        // Mode B walk-up works across all 16 verified Leonida safehouse zones.
        assert_eq!(PLAYER_SAFEHOUSE_ZONES.len(), 16);
        for &(name, c, _) in PLAYER_SAFEHOUSE_ZONES {
            let pos = Vec3::new(c[0], c[1], c[2]);
            assert!(
                is_in_any_safehouse(pos),
                "safehouse '{name}' center should satisfy is_in_any_safehouse"
            );
            assert_eq!(
                select_spawn_mode(pos),
                SpawnMode::WalkUpAtJasonsCrib,
                "safehouse '{name}' should trigger Mode B walk-up"
            );
            let spawn = choose_mode_b_spawn(pos);
            assert!(
                spawn.dist_2d(pos) >= 3.0,
                "Mode B spawn at safehouse '{name}' should not pop directly on player"
            );
        }
        // Story cribs explicitly verified: Crosstown nm16, Y Hotel Lobby & 2F Suite, Starlet Motel, Billionaire Penthouse.
        let crosstown = Vec3::new(-475.00, 1232.06, 11.10);
        assert!(is_in_any_safehouse(crosstown));
        assert_eq!(select_spawn_mode(crosstown), SpawnMode::WalkUpAtJasonsCrib);
        let y_hotel_2f = Vec3::new(1942.59, 1584.75, 72.03);
        assert!(is_in_any_safehouse(y_hotel_2f));
        assert_eq!(select_spawn_mode(y_hotel_2f), SpawnMode::WalkUpAtJasonsCrib);
        assert!(
            (choose_mode_b_spawn(y_hotel_2f).z - 72.03).abs() < 1.0,
            "Y Hotel 2F Suite fallback spawn must stay on the 2F Suite vertical band, not Lobby"
        );
        let penthouse = Vec3::new(0.47, -943.63, 183.33);
        assert!(is_in_any_safehouse(penthouse));
        assert_eq!(select_spawn_mode(penthouse), SpawnMode::WalkUpAtJasonsCrib);
        // Street level directly below the 183 m Billionaire Penthouse must NOT falsely match the penthouse.
        let street_below_penthouse = Vec3::new(0.47, -943.63, 3.0);
        assert!(!is_in_any_safehouse(street_below_penthouse));
        assert_eq!(select_spawn_mode(street_below_penthouse), SpawnMode::PickupAtMandyHouse);
    }

    #[test]
    fn nearest_safehouse_gps_and_arch_keys_cover_all_cribs() {
        let (lbl_j, pos_j) = nearest_safehouse_for_gps(MANDY_HOUSE_PICKUP_POS, ActiveProtagonist::Jason);
        assert_eq!(lbl_j, "Jason's Place");
        assert_eq!(pos_j, JASON_CRIB_DISMISS_STREET);

        let (lbl_l, pos_l) = nearest_safehouse_for_gps(MANDY_HOUSE_PICKUP_POS, ActiveProtagonist::Lucia);
        assert_eq!(lbl_l, "Your Place");
        assert_eq!(pos_l, JASON_CRIB_DISMISS_STREET);

        // Near Jack of Hearts -> routes to Crosstown Story Apartment (nm16) ~201 m away.
        let (lbl_nm16, pos_nm16) =
            nearest_safehouse_for_gps(Vec3::new(-676.60, 1231.90, 2.80), ActiveProtagonist::Lucia);
        assert_eq!(lbl_nm16, "Your Place");
        assert!(pos_nm16.dist_2d(Vec3::new(-475.00, 1232.06, 11.10)) < 1.0);

        // Near Y Hotel -> routes to street-level Lobby (Z=3.60), never the 2F Suite (Z=72.03).
        let (_, pos_y) = nearest_safehouse_for_gps(Vec3::new(1930.0, 1585.0, 4.0), ActiveProtagonist::Lucia);
        assert!((pos_y.z - 3.60).abs() < 0.5);

        assert_eq!(KNOWN_SAFEHOUSE_ARCH_KEYS.len(), 7);
        assert!(is_known_safehouse_arch_key(0xAE53_9E55_AEBE_E456)); // Crosstown nm16
        assert!(is_known_safehouse_arch_key(0x11FF_7832_FCA6_0BC2)); // Billionaire Penthouse
        assert!(!is_known_safehouse_arch_key(0));
        assert!(!is_known_safehouse_arch_key(0xDEAD_BEEF));
    }

    #[test]
    fn mode_b_spawn_avoids_popping_directly_on_player() {
        // Upstairs inside house or on the raised deck directly above the stairs -> ground-level stairs foot (~5s walk up)
        assert_eq!(choose_mode_b_spawn(JASON_CRIB_CENTER), JASON_CRIB_STAIRS_FOOT);
        assert_eq!(
            choose_mode_b_spawn(Vec3::new(-2355.00, -5521.70, 7.00)),
            JASON_CRIB_STAIRS_FOOT
        );
        // Downstairs right by the foot of the stairs -> fallback to ground-level south yard so she never pops in on screen
        assert_eq!(choose_mode_b_spawn(JASON_CRIB_STAIRS_FOOT), JASON_CRIB_SOUTH_YARD);
        assert_eq!(
            choose_mode_b_spawn(Vec3::new(-2353.00, -5526.00, 3.10)),
            JASON_CRIB_SOUTH_YARD
        );
        // Downstairs further away in the yard -> stairs foot is well clear
        assert_eq!(choose_mode_b_spawn(JASON_CRIB_SOUTH_YARD), JASON_CRIB_STAIRS_FOOT);
    }

    #[test]
    fn crib_prompts_require_safehouse_foot_proximity_and_idle_ui() {
        let near = Vec3::new(JASON_CRIB_CENTER.x + 1.5, JASON_CRIB_CENTER.y, JASON_CRIB_CENTER.z);
        assert!(should_show_crib_prompts(JASON_CRIB_CENTER, near, false, false, false, false, false));
        // Inside vehicle -> hidden
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, near, true, false, false, false, false));
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, near, false, true, false, false, false));
        // Phone / modal / scene active -> hidden
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, near, false, false, true, false, false));
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, near, false, false, false, true, false));
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, near, false, false, false, false, true));
        // Outside safehouse -> hidden
        assert!(!should_show_crib_prompts(
            MANDY_HOUSE_PICKUP_POS,
            Vec3::new(MANDY_HOUSE_PICKUP_POS.x + 1.0, MANDY_HOUSE_PICKUP_POS.y, MANDY_HOUSE_PICKUP_POS.z),
            false,
            false,
            false,
            false,
            false
        ));
        // Too far (> 4.2m) -> hidden
        let far = Vec3::new(JASON_CRIB_CENTER.x + 6.0, JASON_CRIB_CENTER.y, JASON_CRIB_CENTER.z);
        assert!(!should_show_crib_prompts(JASON_CRIB_CENTER, far, false, false, false, false, false));
    }

    #[test]
    fn mode_a_defers_spawn_when_far_from_mandys_house() {
        // Right outside Mandy's house or within 120m -> spawn immediately
        assert!(!should_defer_pickup_spawn(SpawnMode::PickupAtMandyHouse, MANDY_HOUSE_PICKUP_POS));
        let nearby = Vec3::new(MANDY_HOUSE_PICKUP_POS.x + 100.0, MANDY_HOUSE_PICKUP_POS.y, MANDY_HOUSE_PICKUP_POS.z);
        assert!(!should_defer_pickup_spawn(SpawnMode::PickupAtMandyHouse, nearby));
        // Far across Leonida (> 120m) -> defer spawn until Jason approaches
        let far = Vec3::new(MANDY_HOUSE_PICKUP_POS.x + 250.0, MANDY_HOUSE_PICKUP_POS.y, MANDY_HOUSE_PICKUP_POS.z);
        assert!(should_defer_pickup_spawn(SpawnMode::PickupAtMandyHouse, far));
        assert!(should_defer_pickup_spawn(SpawnMode::PickupAtMandyHouse, Vec3::new(0.0, 0.0, 5.0)));
        // Mode B never defers
        assert!(!should_defer_pickup_spawn(SpawnMode::WalkUpAtJasonsCrib, JASON_CRIB_CENTER));
    }

    #[test]
    fn blip_hashes_match_expected_joaat() {
        assert_eq!(BLIP_STYLE_OBJECTIVE, 0x1857_A152);
        assert_ne!(BLIP_SPRITE_PARTNER, 0);
    }

    #[test]
    fn cash_deduction_clamps_to_wallet_and_mandy_is_free() {
        assert_eq!(CompanionSpec::mandy().rate_usd, 0);
        assert_eq!(crate::rva::compute_cash_deduction(0, 5000), 0);
        assert_eq!(crate::rva::compute_cash_deduction(300, 5000), 300);
        assert_eq!(crate::rva::compute_cash_deduction(300, 125), 125);
        assert_eq!(crate::rva::compute_cash_deduction(300, 0), 0);
        assert_eq!(crate::rva::compute_cash_deduction(300, -50), 0);
        for (idx, ad) in crate::fappages::FAPPAGES_ADS.iter().enumerate() {
            let spec = ad.to_companion_spec(idx);
            assert_eq!(spec.rate_usd, ad.rate_usd);
            assert!(spec.rate_usd >= 150, "ad {} missing rate_usd", ad.display_name);
        }
    }

    #[test]
    fn anti_flee_detects_companion_bolting_even_when_chased() {
        let p0 = Vec3::new(0.0, 0.0, 8.0);
        let m0 = Vec3::new(3.0, 0.0, 8.0);
        // Companion bolts away (+6m) while player chases (+4m) -> MUST still trigger indoors!
        let p1_chase = Vec3::new(4.0, 0.0, 8.0);
        let m1_flee = Vec3::new(9.0, 0.0, 8.0);
        let (fleeing, away) = is_companion_fleeing_away(p0, m0, p1_chase, m1_flee, true);
        assert!(fleeing, "expected fleeing when companion bolts while chased (away={away:.2})");
        assert!((away - 6.0).abs() < 0.01);

        // Companion walks TOWARD player -> never triggers
        let m1_toward = Vec3::new(1.0, 0.0, 8.0);
        assert!(!is_companion_fleeing_away(p0, m0, p0, m1_toward, true).0);

        // Normal following behind moving player (companion moves in player's direction, closing gap)
        let p1_walk = Vec3::new(-4.0, 0.0, 8.0);
        let m1_follow = Vec3::new(-1.0, 0.0, 8.0);
        assert!(!is_companion_fleeing_away(p0, m0, p1_walk, m1_follow, true).0);

        // Outdoors threshold requires > 12m distance and >= 5m radial departure
        let m0_out = Vec3::new(8.0, 0.0, 3.0);
        let m1_out_flee = Vec3::new(14.5, 0.0, 3.0);
        assert!(is_companion_fleeing_away(Vec3::new(0.0, 0.0, 3.0), m0_out, Vec3::new(1.0, 0.0, 3.0), m1_out_flee, false).0);
    }

    #[test]
    fn partner_switch_covers_proximity_and_invitations_only_for_the_two_leads() {
        for key in [None, Some(JASON_MODEL_KEY), Some(LUCIA_MODEL_KEY)] {
            assert!(allow_partner_actions(true, key));
            assert!(!allow_partner_actions(false, key));
        }
        for key in [MANDY_MODEL_KEY, 0x1234] {
            assert!(allow_partner_actions(false, Some(key)));
            assert!(allow_partner_actions(true, Some(key)));
        }
    }

    #[test]
    fn y_hotel_room_counts_as_home_but_gps_stays_in_the_lobby() {
        for room in [Vec3::new(2001.7, 1598.4, 25.8), Vec3::new(1994.3, 1583.8, 25.7)] {
            assert!(is_in_any_safehouse(room));
            assert_eq!(select_spawn_mode(room), SpawnMode::WalkUpAtJasonsCrib);
            let (_, gps) = nearest_safehouse_for_gps(room, ActiveProtagonist::Jason);
            assert_eq!(gps.z, 3.60);
        }
        assert!(!is_in_any_safehouse(Vec3::new(2001.7, 1598.4, 120.0)));
    }

    #[test]
    fn safehouse_interaction_toggle_suppresses_only_apartment_furniture_prompts() {
        // Enabled: furniture allowed indoors and outdoors
        assert!(should_allow_safehouse_furniture(true, true));
        assert!(should_allow_safehouse_furniture(false, true));

        // Disabled: suppressed ONLY inside apartment/safehouse; outdoors/cars still allowed
        assert!(!should_allow_safehouse_furniture(true, false));
        assert!(should_allow_safehouse_furniture(false, false));
    }

    #[test]
    fn paying_client_visf_payout_and_upsell_never_double_pay() {
        // Locked door side check rejects the Crosstown Apartment exterior/alcove trap (-480.80, 1222.97)
        // and accepts the open inside foyer (-479.40, 1227.70) when Lucia is inside (-471, 1240).
        let lucia = Vec3::new(-471.0, 1240.3, 8.0);
        assert!(
            !is_on_player_side_of_door(CROSSTOWN_APT_FRONT_DOOR, Vec3::new(-480.80, 1222.97, 8.04), lucia),
            "closed vestibule behind front door must be rejected"
        );
        assert!(
            is_on_player_side_of_door(CROSSTOWN_APT_FRONT_DOOR, CROSSTOWN_APT_FOYER_INSIDE, lucia),
            "open apartment foyer must be accepted"
        );
        // Direct VISF session (base unpaid) -> pays base rate once
        assert_eq!(compute_paying_client_visf_payout(400, false, false, false), (400, true, false));
        // Second VISF session after base already paid (e.g., after Pole Show or Lap Dance) -> pays $250 upsell once
        assert_eq!(compute_paying_client_visf_payout(400, true, false, false), (250, false, true));
        // Mid-lap-dance upsell before base paid -> pays base + $250 and marks both paid
        assert_eq!(compute_paying_client_visf_payout(350, false, false, true), (600, true, true));
        // Mid-lap-dance upsell after base already paid -> pays $250 upsell only
        assert_eq!(compute_paying_client_visf_payout(350, true, false, true), (250, false, true));
        // Already paid both base and upsell -> zero double-payout
        assert_eq!(compute_paying_client_visf_payout(400, true, true, false), (0, false, false));
        assert_eq!(compute_paying_client_visf_payout(400, true, true, true), (0, false, false));

        // All Lucia incall client ads (Rows 1..9) produce `is_paying_client = true` specs with VIP scaling,
        // while Row 0 (Lucia's own listing hero card) is NOT a paying client.
        for (idx, ad) in crate::fappages::FAPPAGES_LUCIA_CLIENT_ADS.iter().enumerate() {
            let std_spec = crate::fappages::lucia_client_ad_to_companion_spec(idx, false);
            let vip_spec = crate::fappages::lucia_client_ad_to_companion_spec(idx, true);
            if idx == 0 {
                assert!(!std_spec.is_paying_client, "Row 0 is Lucia's own listing card, not a client");
                assert!(!vip_spec.is_paying_client);
            } else {
                assert!(std_spec.is_paying_client, "client '{}' must be marked is_paying_client", ad.display_name);
                assert!(std_spec.is_male(), "client '{}' must have male_nude_profile", ad.display_name);
                assert!(std_spec.client_request_kind.is_some());
                assert!(std_spec.rate_usd >= 250);
                assert!(vip_spec.rate_usd > std_spec.rate_usd, "VIP tier must pay more than Standard for '{}'", ad.display_name);
            }
        }
    }

    #[test]
    fn player_group_cache_returns_last_valid_handle() {
        let gid = GroupId16([0, 0x0005_0000_0000_0000]);
        remember_player_group(gid);
        assert_eq!(cached_player_group(), Some(gid));
        remember_player_group(GroupId16::default());
        assert_eq!(cached_player_group(), Some(gid));
    }
}

#[cfg(test)]
mod siren_tests {
    use super::*;
    #[test]
    fn duplicate_bookings_are_rejected_across_apps_and_two_guests_keep_their_own_fees() {
        let mut g = Guests::new();
        let dancer = crate::fappages::siren::profile(4000).unwrap().spec;
        let date = crate::fappages::siren::profile(4010).unwrap().spec;
        assert!(g.accept(dancer));
        assert!(!g.accept(dancer));
        g.current.active_spec = g.current.pending_spec.take().unwrap();
        g.current.pending_start = false;
        g.current.phase = Phase::Following {
            mandy: 10,
            mandy_handle: 100,
            blip_id: 1,
            crib_blip_id: 2,
            group: None,
            last_blip_ms: 1,
            last_log_ms: 1,
        };
        assert!(g.accept(date));
        assert!(!g.accept(crate::pester::PESTER_PROFILES[0].to_companion_spec(12)));
        assert!(!g.accept(crate::fappages::FAPPAGES_ADS[0].to_companion_spec(0)));
        assert_eq!(g.current.pending_spec.unwrap().rate_usd, 0);
        assert_eq!(g.others[0].active_spec.rate_usd, 300);
        assert_eq!(
            trio_anchor(true, dancer.is_male(), date.is_male()),
            Some("trio_fff")
        );
        assert_eq!(
            trio_anchor(false, dancer.is_male(), date.is_male()),
            Some("trio_mff")
        );
    }
}
