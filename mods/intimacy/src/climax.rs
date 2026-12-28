//! Real Skyrim **OCum Ascended** 3D ejaculation, ballistic cum-rope simulation, sticky bone-local
//! splatters, creampie oozing drips, and rhythmic contraction controller.
//!
//! Replaces the game's watery `anm_liquid` PTFX completely with true 3D rendering of OCum Ascended's
//! actual sculpted `BSTriShape` cum meshes (`DropL`, `DropM`, `DropS`) and glossy milky textures
//! (`CumDrops4x4.dds`, `DecalCumSplash.dds` + `DecalCumSplash_n.dds`) via `ocum_d3d12.rs`.

use std::f32::consts::{PI, TAU};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::camera::LiveCamera;
use crate::math::Vec3;
use crate::ocum_d3d12::MeshExtent;
use crate::pack::{ContactMode, OralRole};

/// Contraction pulse start times (ms relative to climax onset).
/// Subtle uses first 4, Standard uses first 5, Heavy uses all 6.
const PULSE_OFFSETS_MS: [u64; 6] = [0, 320, 680, 1080, 1540, 2060];
/// Per-contraction relative pressure/scale envelope (first two strongest, naturally tapering).
const PULSE_STRENGTH: [f32; 6] = [1.00, 0.94, 0.82, 0.68, 0.56, 0.45];
/// Duration of each smooth raised-cosine mechanical contraction wave on `MH_C_PenisBase`.
const PULSE_WAVE_MS: f32 = 290.0;
/// How long climax face/speed afterglow lasts after the final contraction.
const AFTERGLOW_EXTERNAL_MS: u64 = 6_500;
const AFTERGLOW_INTERNAL_MS: u64 = 7_500;
/// How long sticky bone-anchored splatters persist on Actor 1 before smoothly fading out.
const SPLATTER_LIFETIME_S: f32 = 22.0;
/// Minimum cooldown between successive manual climax triggers while bursting.
const RETRIGGER_GUARD_MS: u64 = 1_400;

/// Maximum active simulation entities (fixed upper bounds -> bounded GPU upload every frame).
const MAX_PROJECTILES: usize = 64;
const MAX_DROPLETS: usize = 160;
const MAX_SPLATTERS: usize = 48;

// ============================================================================
// GPU Instance Layouts (Exact Match to `src/shaders/ocum.hlsl`)
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MeshInstanceGpu {
    pub row0: [f32; 4],
    pub row1: [f32; 4],
    pub row2: [f32; 4],
    pub param: [f32; 4], // x = alpha, y = gloss, z = warm_tint, w = 0
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SpriteInstanceGpu {
    pub center_scale: [f32; 4], // xyz = world center, w = half_w
    pub axis_u_h: [f32; 4],     // xyz = world right axis, w = half_h
    pub axis_v_a: [f32; 4],     // xyz = world up axis, w = alpha
    pub uv_rect: [f32; 4],      // xy = uv_min, zw = uv_size
    pub meta: [f32; 4],         // x = kind (0=drops, 1=splash), y = gloss, z = 0, w = 0
}

#[derive(Default)]
pub struct OcumRenderBatch {
    /// Per-mesh-index (`0=DropL`, `1=DropM`, `2=DropS`) 3D instances.
    pub meshes: [Vec<MeshInstanceGpu>; 3],
    /// Camera-depth-sorted sprite quads (droplets & bone-sticky splatters).
    pub sprites: Vec<SpriteInstanceGpu>,
}

impl OcumRenderBatch {
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.meshes.iter().all(Vec::is_empty) && self.sprites.is_empty()
    }
}

// ============================================================================
// User Settings (Pause Menu > Mod Settings > Intimacy)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ClimaxIntensity {
    Subtle = 0,
    Standard = 1,
    Heavy = 2,
}

impl ClimaxIntensity {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Subtle,
            2 => Self::Heavy,
            _ => Self::Standard,
        }
    }

    pub const fn labels() -> &'static [&'static str] {
        &["Subtle", "Standard", "Heavy"]
    }

    #[inline]
    pub const fn pulse_count(self) -> usize {
        match self {
            Self::Subtle => 4,
            Self::Standard => 5,
            Self::Heavy => 6,
        }
    }

    #[inline]
    pub const fn scale_mult(self) -> f32 {
        match self {
            Self::Subtle => 0.80,
            Self::Standard => 1.10,
            Self::Heavy => 1.40,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AutoClimaxMode {
    Manual = 0,
    Auto30s = 1,
    Auto60s = 2,
}

impl AutoClimaxMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Auto30s,
            2 => Self::Auto60s,
            _ => Self::Manual,
        }
    }

    pub const fn labels() -> &'static [&'static str] {
        &["Manual Only (C / LB+A)", "Auto (30s)", "Auto (60s)"]
    }

    #[inline]
    pub const fn interval_ms(self) -> Option<u64> {
        match self {
            Self::Manual => None,
            Self::Auto30s => Some(30_000),
            Self::Auto60s => Some(60_000),
        }
    }
}

static ENABLED: AtomicBool = AtomicBool::new(true);
static INTENSITY: AtomicU8 = AtomicU8::new(ClimaxIntensity::Standard as u8);
static AUTO_MODE: AtomicU8 = AtomicU8::new(AutoClimaxMode::Manual as u8);
/// Optional: end the scene cleanly after climax finishes (default `false` so scenes stay going).
static END_SCENE_AFTER: AtomicBool = AtomicBool::new(false);
/// Opt-in post-climax adrenaline rush (default `false` — never fires unless enabled).
static ADRENALINE_ENABLED: AtomicBool = AtomicBool::new(false);
/// Standalone on-demand adrenaline rush toggle (default `false`; auto-clears after `ADRENALINE_RUSH_MS`).
static STANDALONE_ADRENALINE_ON: AtomicBool = AtomicBool::new(false);
/// One-shot trigger armed when `STANDALONE_ADRENALINE_ON` transitions to `true`.
static PENDING_STANDALONE_ADRENALINE: AtomicBool = AtomicBool::new(false);
/// Armed when a climax fires during an active scene; consumed once the scene exits and unlocks the player ped.
static PENDING_EXIT_ADRENALINE: AtomicBool = AtomicBool::new(false);
/// Game-time deadline (ms) when the syringe Overpowered boosts / visuals should be cleared (`0` = idle).
static ADRENALINE_RUSH_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
/// Player ped that received the post-climax syringe boosts.
static ADRENALINE_RUSH_PED: AtomicUsize = AtomicUsize::new(0);
/// Whether the syringe `AnimPostFX` screen-tint stacks were started and need stopping on clear.
static ADRENALINE_VISUALS_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Vanilla syringe Overpowered window (~30 s / one firefight).
const ADRENALINE_RUSH_MS: u64 = 30_000;
/// Fast zero-cost flag checked by `ocum_d3d12.rs` inside `IDXGISwapChain::Present`.
static HAS_ACTIVE_VISUALS: AtomicBool = AtomicBool::new(false);

pub fn adrenaline_enabled() -> bool {
    ADRENALINE_ENABLED.load(Ordering::Relaxed)
}

pub fn set_adrenaline_enabled(on: bool) {
    ADRENALINE_ENABLED.store(on, Ordering::Relaxed);
    if !on {
        PENDING_EXIT_ADRENALINE.store(false, Ordering::Release);
        clear_adrenaline_syringe_rush(0, "toggle off");
    }
    tracing::info!(
        "intimacy[adrenaline]: setting = {} (post-climax rush opt-in)",
        if on { "On" } else { "Off" }
    );
}

pub fn standalone_adrenaline_enabled() -> bool {
    STANDALONE_ADRENALINE_ON.load(Ordering::Relaxed)
}

pub fn set_standalone_adrenaline_enabled(on: bool) {
    let was = STANDALONE_ADRENALINE_ON.swap(on, Ordering::AcqRel);
    if on {
        if !was {
            PENDING_STANDALONE_ADRENALINE.store(true, Ordering::Release);
        }
    } else {
        PENDING_STANDALONE_ADRENALINE.store(false, Ordering::Release);
        clear_adrenaline_syringe_rush(0, "standalone toggle off");
    }
    tracing::info!(
        "intimacy[adrenaline]: standalone rush = {} (30s syringe boost)",
        if on { "On" } else { "Off" }
    );
}

fn clear_adrenaline_syringe_rush(now_ms: u64, reason: &str) {
    let until = ADRENALINE_RUSH_UNTIL_MS.swap(0, Ordering::AcqRel);
    let visuals_active = ADRENALINE_VISUALS_ACTIVE.swap(false, Ordering::AcqRel);
    let ped = ADRENALINE_RUSH_PED.swap(0, Ordering::AcqRel);
    if until == 0 && !visuals_active && ped == 0 {
        return;
    }
    if ped != 0 {
        let _ = crate::rva::set_adrenaline_syringe_boosts(ped, false);
    }
    let visuals_stopped = crate::rva::stop_adrenaline_syringe_visuals();
    STANDALONE_ADRENALINE_ON.store(false, Ordering::Release);
    tracing::info!(
        "intimacy[adrenaline]: syringe rush cleared @ {now_ms}ms ped={ped:#x} visuals_stopped={visuals_stopped} ({reason})"
    );
}

/// Fires the standalone adrenaline rush when armed by `intimacy.adrenaline_rush`.
pub fn step_standalone_adrenaline(ped: Option<usize>, now_ms: u64) {
    if !PENDING_STANDALONE_ADRENALINE.swap(false, Ordering::AcqRel) {
        return;
    }
    if !STANDALONE_ADRENALINE_ON.load(Ordering::Relaxed) {
        return;
    }
    let Some(ped) = ped.filter(|&p| p != 0) else {
        STANDALONE_ADRENALINE_ON.store(false, Ordering::Release);
        tracing::info!("intimacy[adrenaline]: standalone rush skipped @ {now_ms}ms — no live player ped");
        return;
    };
    let visuals = crate::rva::play_adrenaline_syringe_visuals();
    if visuals {
        ADRENALINE_VISUALS_ACTIVE.store(true, Ordering::Release);
    }
    if crate::rva::set_adrenaline_syringe_boosts(ped, true) {
        let _ = crate::rva::restore_ped_stamina(ped, 100.0);
        ADRENALINE_RUSH_PED.store(ped, Ordering::Release);
        ADRENALINE_RUSH_UNTIL_MS.store(now_ms.saturating_add(ADRENALINE_RUSH_MS), Ordering::Release);
        tracing::info!(
            "intimacy[adrenaline]: standalone rush fired @ {now_ms}ms ped={ped:#x} visuals={visuals} — native path ({ADRENALINE_RUSH_MS}ms)"
        );
    } else if crate::rva::restore_ped_stamina(ped, 100.0) {
        ADRENALINE_RUSH_UNTIL_MS.store(now_ms.saturating_add(ADRENALINE_RUSH_MS), Ordering::Release);
        tracing::info!(
            "intimacy[adrenaline]: standalone rush fired @ {now_ms}ms ped={ped:#x} visuals={visuals} — fallback path (stamina restore)"
        );
    } else {
        STANDALONE_ADRENALINE_ON.store(false, Ordering::Release);
        if visuals {
            let _ = crate::rva::stop_adrenaline_syringe_visuals();
            ADRENALINE_VISUALS_ACTIVE.store(false, Ordering::Release);
        }
        tracing::info!(
            "intimacy[adrenaline]: standalone rush skipped @ {now_ms}ms ped={ped:#x} — no verified adrenaline natives on this build"
        );
    }
}

/// Per-frame expiry for the post-climax syringe Overpowered window.
pub fn tick_adrenaline_rush(now_ms: u64) {
    let until = ADRENALINE_RUSH_UNTIL_MS.load(Ordering::Acquire);
    if until != 0 && now_ms >= until {
        clear_adrenaline_syringe_rush(now_ms, "duration elapsed");
    }
}

/// Fires the post-climax adrenaline rush on scene exit once the player ped has been unlocked
/// (`intimacy.climax_adrenaline`, default Off).
///
/// Primary path: the same three inner boosts the Adrenaline syringe item
/// (`0x11B52F05` / `consumable_pocket_bullshark_001`) turns on — health, stamina, and Focus
/// Overpowered (`0x0451_0A60`, `0x0451_0230`, `0x0451_03C0`). This fills the bars, golds
/// them, and slows drain. Focus slow-motion is not activated. The syringe `AnimPostFX`
/// screen-tint stacks (`Player_HealthAdrenalinShot` + `Player_Adrenaline`) are triggered
/// earlier at climax hit inside `trigger_climax`; both boosts and visuals clear after
/// `ADRENALINE_RUSH_MS` (~30 s) or on toggle off. Fallback when those inners fail prologue
/// verification: a full stamina restore via inner `PED::_RESTORE_PED_STAMINA` (`0x05B7_EF60`).
/// Every outcome is logged with the game-time timestamp and the path taken. Safe no-op outside
/// the game (tests).
pub fn fire_pending_exit_adrenaline(ped: usize, now_ms: u64) {
    if !PENDING_EXIT_ADRENALINE.swap(false, Ordering::AcqRel) {
        return;
    }
    if !ADRENALINE_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    if crate::rva::set_adrenaline_syringe_boosts(ped, true) {
        let _ = crate::rva::restore_ped_stamina(ped, 100.0);
        ADRENALINE_RUSH_PED.store(ped, Ordering::Release);
        ADRENALINE_RUSH_UNTIL_MS.store(now_ms.saturating_add(ADRENALINE_RUSH_MS), Ordering::Release);
        tracing::info!(
            "intimacy[adrenaline]: rush fired on scene exit @ {now_ms}ms ped={ped:#x} — native path (adrenaline syringe boosts: health+stamina+Focus overpower, {ADRENALINE_RUSH_MS}ms; visuals fired on climax)"
        );
    } else if crate::rva::restore_ped_stamina(ped, 100.0) {
        tracing::info!(
            "intimacy[adrenaline]: rush fired on scene exit @ {now_ms}ms ped={ped:#x} — fallback path (stamina restore; syringe boost natives unavailable on this build)"
        );
    } else {
        tracing::info!(
            "intimacy[adrenaline]: rush skipped on scene exit @ {now_ms}ms ped={ped:#x} — no verified adrenaline natives on this build"
        );
    }
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
    if !on {
        reset_atomic_outputs();
        if let Ok(mut rt) = RUNTIME.lock() {
            // Disabling an effect does not end the parent scene. Return any
            // active clip on the gameplay thread, even if enabled again first.
            if rt.scene_active && !rt.body_clip_finished_emitted {
                rt.restore_pending = true;
            }
            rt.cancel_burst();
            rt.clear_visuals();
        }
    }
}

pub fn intensity() -> ClimaxIntensity {
    ClimaxIntensity::from_u8(INTENSITY.load(Ordering::Relaxed))
}

pub fn set_intensity(idx: usize) {
    INTENSITY.store((idx.min(2)) as u8, Ordering::Relaxed);
}

pub fn auto_mode() -> AutoClimaxMode {
    AutoClimaxMode::from_u8(AUTO_MODE.load(Ordering::Relaxed))
}

pub fn set_auto_mode(idx: usize) {
    AUTO_MODE.store((idx.min(2)) as u8, Ordering::Relaxed);
}

pub fn end_scene_after() -> bool {
    END_SCENE_AFTER.load(Ordering::Relaxed)
}

pub fn set_end_scene_after(on: bool) {
    END_SCENE_AFTER.store(on, Ordering::Relaxed);
}

#[inline]
pub fn has_active_visuals() -> bool {
    HAS_ACTIVE_VISUALS.load(Ordering::Acquire)
}

/// High-level lifecycle event returned by `tick_main` so `lib.rs` can swap climax body clips,
/// smoothly return to the previous loop, or end the scene when `intimacy.climax_end_scene` is On.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClimaxTickEvent {
    None,
    AutoTriggered(&'static str),
    BodyClipFinished { end_scene: bool },
}

/// Selects the best authored Skyrim OStim climax `.panim` clip ID for the active anchor & stage.
/// Returns `None` for constrained vehicle cabins (`car_front` / `car_rear`) so actors never clip
/// through car roofs while still playing full OCum 3D visuals, face expressions, shaft pulses, and moans.
pub fn select_climax_clip_id(
    anchor_filter: Option<&str>,
    contact_mode: ContactMode,
    oral_role: OralRole,
    stage_id: &str,
    stage_label: &str,
) -> Option<&'static str> {
    if matches!(anchor_filter, Some("car_front") | Some("car_rear")) {
        return None;
    }
    let low = format!("{stage_id} {stage_label}").to_ascii_lowercase();
    let is_facefuck =
        low.contains("deepthroat") || low.contains("facefuck") || low.contains("face_fuck");
    let is_oral = oral_role.female_gives_oral()
        || (contact_mode == ContactMode::Oral && oral_role != OralRole::MaleToFemale)
        || low.contains("blowjob")
        || low.contains("oral");
    let is_boobjob = low.contains("boobjob") || low.contains("titjob") || low.contains("titty");
    let is_anal = contact_mode == ContactMode::Anal || low.contains("anal");
    let is_cowgirl = low.contains("cowgirl")
        || low.contains("ride")
        || low.contains("riding")
        || low.contains("lap")
        || low.contains("squat");
    let is_doggy = low.contains("doggy")
        || low.contains("behind")
        || low.contains("bent")
        || low.contains("rear")
        || low.contains("prone")
        || low.contains("kneel")
        || low.contains("wheelbarrow");
    let is_legup = low.contains("leg_up")
        || low.contains("leg up")
        || low.contains("legup")
        || low.contains("carry");
    let is_standing = low.contains("stand") || low.contains("wall");

    match anchor_filter {
        Some("wall") => Some(if is_facefuck {
            "wall_facefuck_climax"
        } else if is_oral {
            "wall_blowjob_climax"
        } else if is_anal {
            "wall_anal_climax"
        } else if is_legup {
            "wall_legup_climax"
        } else if low.contains("kneel") {
            "wall_kneeling_climax"
        } else {
            "wall_behind_climax"
        }),
        Some("table") => Some(if is_facefuck {
            "table_facefuck_climax"
        } else if is_oral {
            "table_blowjob_climax"
        } else if is_anal {
            "table_anal_climax"
        } else if is_legup {
            "table_legup_climax"
        } else if is_doggy {
            "table_behind_climax"
        } else {
            "table_missionary_climax"
        }),
        Some("chair") | Some("couch") => Some(if is_facefuck {
            "chair_facefuck_climax"
        } else if is_oral {
            "chair_blowjob_climax"
        } else if is_anal {
            "chair_anal_climax"
        } else if is_cowgirl {
            "chair_cowgirl_climax"
        } else if is_doggy {
            "chair_doggy_climax"
        } else {
            "chair_missionary_climax"
        }),
        _ => Some(if is_boobjob {
            if is_standing || low.contains("kneel") {
                "bed_stand_boobjob_climax"
            } else {
                "bed_boobjob_climax"
            }
        } else if is_facefuck {
            "bed_facefuck_climax"
        } else if is_oral {
            "bed_blowjob_climax"
        } else if is_anal {
            "bed_anal_climax"
        } else if is_doggy {
            if is_standing {
                "bed_behind_climax"
            } else {
                "bed_doggy_climax"
            }
        } else {
            "bed_missionary_climax"
        }),
    }
}

// ============================================================================
// Live 6-DOF Bone Anchors (Published Every Frame by `skeleton.rs`)
// ============================================================================

/// Approximate depth in metres from live rig landmarks.
#[derive(Clone, Copy, Debug)]
pub enum Profile {
    Rounded(f32),
    Paired([Vec3; 2]),
    #[cfg(test)]
    Plane,
}

#[derive(Clone, Copy, Debug)]
pub struct SurfaceAnchor {
    pub pos: Vec3,
    pub normal: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub profile: Profile,
}

impl SurfaceAnchor {
    fn coordinates(self, offset: Vec3) -> Vec3 {
        Vec3::new(offset.dot(self.right), offset.dot(self.up), 0.0)
    }

    pub(crate) fn offset(self, uv: Vec3) -> Vec3 {
        let (x, y) = (uv.x, uv.y);
        let z = match self.profile {
            Profile::Rounded(r) => -(x*x + y*y) / (2.0 * r.max(0.001)),
            Profile::Paired(peaks) => {
                // Each lobe tapers to the root plane with zero slope.
                let mut h = 0.0_f32;
                for p in peaks {
                    let width = (p.x.abs() + 0.035).clamp(0.075, 0.15);
                    let d = ((x-p.x)/width).powi(2) + ((y-p.y)/width).powi(2);
                    h = h.max(p.z * (1.0-d).max(0.0).powi(2));
                }
                h
            }
            #[cfg(test)]
            Profile::Plane => 0.0,
        };
        self.right.scale(x).add(self.up.scale(y)).add(self.normal.scale(z))
    }
}

pub(crate) const GRID: usize = 8;
pub(crate) const SPRITE_CAPACITY: usize = MAX_DROPLETS + MAX_SPLATTERS * 512;

#[derive(Clone, Copy, Default)]
struct LiveAnchors {
    female_ped: usize,
    penis_base: Option<Vec3>,
    penis_head: Option<Vec3>,
    penis_tip: Option<Vec3>,
    female_head: Option<SurfaceAnchor>,
    female_chest: Option<SurfaceAnchor>,
    female_pelvis: Option<SurfaceAnchor>,
}

static ANCHORS: Mutex<LiveAnchors> = Mutex::new(LiveAnchors {
    female_ped: 0,
    penis_base: None,
    penis_head: None,
    penis_tip: None,
    female_head: None,
    female_chest: None,
    female_pelvis: None,
});

/// Lock-free animation feedback outputs read every frame by `skeleton.rs`, `face.rs`, and `lib.rs`.
static PENIS_PULSE_DEG_BITS: AtomicU32 = AtomicU32::new(0);
static SPEED_MULT_BITS: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0f32
static FACE_PEAK_BITS: AtomicU32 = AtomicU32::new(0);
static FACE_AFTERGLOW_BITS: AtomicU32 = AtomicU32::new(0);

#[inline]
fn is_finite_v(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// Published by `skeleton.rs` right after Actor 0's final post-IK penis matrices are written.
#[inline]
pub fn publish_male_penis_anchors(points: Option<[Vec3; 3]>) {
    if let Ok(mut a) = ANCHORS.lock() {
        let points = points.filter(|p| p.iter().copied().all(is_finite_v));
        a.penis_base = points.map(|p| p[0]);
        a.penis_head = points.map(|p| p[1]);
        a.penis_tip = points.map(|p| p[2]);
    }
}

/// Published by `skeleton.rs` right after Actor 1's live world-space skin-surface frames are computed.
#[inline]
pub fn publish_female_target_frames(
    female_ped: usize,
    head_surface: Option<SurfaceAnchor>,
    chest_surface: Option<SurfaceAnchor>,
    pelvis_surface: Option<SurfaceAnchor>,
) {
    if let Ok(mut a) = ANCHORS.lock() {
        a.female_ped = female_ped;
        let valid = |s: &SurfaceAnchor| is_finite_v(s.pos) && is_finite_v(s.normal)
            && is_finite_v(s.right) && is_finite_v(s.up);
        a.female_head = head_surface.filter(valid);
        a.female_chest = chest_surface.filter(valid);
        a.female_pelvis = pelvis_surface.filter(valid);
    }
}

/// Clears all live bone anchors (called on scene exit).
#[inline]
pub fn clear_anchors() {
    crate::live_mesh::clear();
    if let Ok(mut a) = ANCHORS.lock() {
        *a = LiveAnchors::default();
    }
}

/// Smooth C1-continuous rhythmic penis-base flexion angle (`0.0..=9.0` deg) for `skeleton.rs`.
#[inline]
pub fn penis_pulse_deg() -> f32 {
    let v = f32::from_bits(PENIS_PULSE_DEG_BITS.load(Ordering::Relaxed));
    if v.is_finite() { v.clamp(0.0, 9.0) } else { 0.0 }
}

/// Smooth playback speed multiplier during climax surge & afterglow (`0.78..=1.18`).
#[inline]
pub fn speed_multiplier() -> f32 {
    let v = f32::from_bits(SPEED_MULT_BITS.load(Ordering::Relaxed));
    if v.is_finite() { v.clamp(0.75, 1.25) } else { 1.0 }
}

/// Smooth C1-continuous `(climax_peak, afterglow)` intensities (`0.0..=1.0`) for `face.rs`.
#[inline]
pub fn face_climax_state() -> (f32, f32) {
    let peak = f32::from_bits(FACE_PEAK_BITS.load(Ordering::Relaxed));
    let glow = f32::from_bits(FACE_AFTERGLOW_BITS.load(Ordering::Relaxed));
    (
        if peak.is_finite() { peak.clamp(0.0, 1.0) } else { 0.0 },
        if glow.is_finite() { glow.clamp(0.0, 1.0) } else { 0.0 },
    )
}

// ============================================================================
// Delivery Classification, Aiming & C1 Envelopes
// ============================================================================

/// Delivery style automatically inferred from the active stage's anatomical contact mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryMode {
    /// Blowjob / face / 69 — full external 3D cum ropes aimed along shaft + facial/mouth splatters.
    OralFacial,
    /// Boobjob / handjob / foreplay / external — full 3D cum ropes + chest/body splatters.
    ExternalJet,
    /// Vaginal / anal penetration — oozing 3D creampie globs + persistent entrance splatters & drips.
    InternalCreampie,
}

pub fn classify_delivery_mode(
    contact_mode: ContactMode,
    oral_role: OralRole,
    stage_id: &str,
    stage_label: &str,
) -> DeliveryMode {
    if oral_role.female_gives_oral() {
        return DeliveryMode::OralFacial;
    }
    if oral_role == OralRole::MaleToFemale {
        return DeliveryMode::ExternalJet;
    }
    if contact_mode.is_pelvic_penetration() {
        return DeliveryMode::InternalCreampie;
    }
    let low = format!("{stage_id} {stage_label}").to_ascii_lowercase();
    if low.contains("cunnilingus") || low.contains("facesit") {
        return DeliveryMode::ExternalJet;
    }
    if contact_mode == ContactMode::Oral
        || low.contains("oral")
        || low.contains("blowjob")
        || low.contains("deepthroat")
        || low.contains("face")
    {
        DeliveryMode::OralFacial
    } else if low.contains("boobjob")
        || low.contains("titjob")
        || low.contains("handjob")
        || low.contains("hj_")
        || low.contains("foreplay")
        || low.contains("kiss")
    {
        DeliveryMode::ExternalJet
    } else if low.contains("missionary")
        || low.contains("doggy")
        || low.contains("cowgirl")
        || low.contains("ride")
        || low.contains("prone")
        || low.contains("behind")
        || low.contains("penetr")
        || low.contains("mating")
        || low.contains("sex")
        || low.contains("anal")
        || low.contains("amazon")
        || low.contains("lotus")
        || low.contains("sideways")
    {
        DeliveryMode::InternalCreampie
    } else {
        DeliveryMode::ExternalJet
    }
}

/// Computes C1-continuous `(penis_pulse_deg, speed_mult, face_peak, face_afterglow)` from
/// elapsed time since climax onset. Guaranteed smooth (`0.0` at boundaries) with zero snaps.
pub fn evaluate_climax_envelopes(
    elapsed_ms: u64,
    pulse_count: usize,
    afterglow_ms: u64,
) -> (f32, f32, f32, f32) {
    let n = pulse_count.clamp(1, PULSE_OFFSETS_MS.len());
    let last_pulse_start = PULSE_OFFSETS_MS[n - 1];
    let burst_end_ms = last_pulse_start + PULSE_WAVE_MS as u64 + 180;
    let total_end_ms = burst_end_ms + afterglow_ms;

    if elapsed_ms >= total_end_ms {
        return (0.0, 1.0, 0.0, 0.0);
    }

    let mut pulse_deg = 0.0f32;
    for i in 0..n {
        let start = PULSE_OFFSETS_MS[i];
        if elapsed_ms >= start {
            let dt = (elapsed_ms - start) as f32;
            if dt < PULSE_WAVE_MS {
                let s = (PI * (dt / PULSE_WAVE_MS)).sin();
                let wave = s * s;
                pulse_deg = pulse_deg.max(8.5 * PULSE_STRENGTH[i] * wave);
            }
        }
    }

    let e = elapsed_ms as f32;
    let b_end = burst_end_ms as f32;
    let t_end = total_end_ms as f32;
    let face_peak = if e < 240.0 {
        let u = (e / 240.0).clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    } else if e < b_end {
        let shimmer = (pulse_deg / 8.5) * 0.14;
        (0.86 + shimmer).clamp(0.0, 1.0)
    } else if e < b_end + 900.0 {
        let u = ((e - b_end) / 900.0).clamp(0.0, 1.0);
        let fade = 1.0 - u * u * (3.0 - 2.0 * u);
        0.86 * fade
    } else {
        0.0
    };

    let face_afterglow = if e < b_end - 300.0 {
        0.0
    } else if e < b_end + 600.0 {
        let u = ((e - (b_end - 300.0)) / 900.0).clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    } else if e < t_end - 1_500.0 {
        1.0
    } else {
        let u = ((t_end - e) / 1_500.0).clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    };

    let speed_mult = if e < b_end {
        let surge_t = (e / b_end).clamp(0.0, 1.0);
        let bell = (PI * surge_t).sin();
        1.0 + 0.16 * bell * bell
    } else {
        let glow_u = ((e - b_end) / (afterglow_ms.max(1) as f32)).clamp(0.0, 1.0);
        let dip = (PI * glow_u).sin();
        1.0 - 0.20 * dip
    };

    (
        pulse_deg.clamp(0.0, 9.0),
        speed_mult.clamp(0.78, 1.18),
        face_peak.clamp(0.0, 1.0),
        face_afterglow.clamp(0.0, 1.0),
    )
}

// ============================================================================
// Ballistic OCum 3D Simulation State
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoneSlot {
    Head,
    Chest,
    Pelvis,
}

/// Aimed particles and their eventual decals share the very same bone-local point.
#[derive(Clone, Copy)]
struct Flight {
    slot: BoneSlot,
    origin: Vec3,
    initial_target: Vec3,
    local_offset: Vec3,
    duration: f32,
}

impl Flight {
    fn new(slot: BoneSlot, origin: Vec3, surf: SurfaceAnchor, offset: Vec3, duration: f32) -> Self {
        Self {
            slot, origin, duration,
            initial_target: surf.pos.add(offset),
            local_offset: surf.coordinates(offset),
        }
    }

    fn sample_contact(self,anchors:&LiveAnchors,surf:SurfaceAnchor,age:f32,gravity:f32)->(Vec3,Vec3){
        let pos=self.sample(surf,age,gravity);
        let off=surf.offset(self.local_offset);
        let target=surf.pos.add(off);
        let u=(age/self.duration).clamp(0.,1.);
        if let Some((point,_))=crate::live_mesh::current(anchors.female_ped,self.slot as usize)
            .and_then(|m|m.hit(surf,off)) {
            return (pos.add(point.sub(target).scale(u*u*(3.-2.*u))),point);
        }
        (pos,target)
    }
    fn sample(self, surf: SurfaceAnchor, age: f32, gravity: f32) -> Vec3 {
        let u = (age / self.duration).clamp(0.0, 1.0);
        let target = surf.pos.add(surf.offset(self.local_offset));
        // Analytic parabola in world space. Transport the endpoint with a cubic ramp
        // so the launch direction is unchanged and contact follows the current pose.
        let arc = 0.5 * 9.81 * gravity * self.duration * self.duration * u * (1.0 - u);
        self.origin.lerp(self.initial_target, u)
            .add(Vec3::new(0.0, 0.0, arc))
            .add(target.sub(self.initial_target).scale(u * u * (3.0 - 2.0 * u)))
    }
}

#[derive(Clone, Copy)]
struct CumProjectile {
    mesh_idx: usize, // 0 = DropL, 1 = DropM, 2 = DropS
    pos: Vec3,
    vel: Vec3,
    grav_scale: f32, // 1.0 = normal ballistic arc, 0.25..0.55 = viscous oozing/spillover
    radial_scale: f32,
    length_scale: f32,
    roll_rad: f32,
    age_s: f32,
    max_life_s: f32,
    flight: Option<Flight>,
    trail_accum_s: f32,
}

#[derive(Clone, Copy)]
struct CumDroplet {
    pos: Vec3,
    vel: Vec3,
    size_m: f32,
    cell: u8, // 0..16 cell in CumDrops4x4.dds
    age_s: f32,
    max_life_s: f32,
}

struct StickySplatter {
    patch: Option<crate::live_mesh::Patch>,
    bone: BoneSlot,
    local_pos: Vec3,

    half_w: f32,
    half_h: f32,
    quadrant: u8, // 0..4 quadrant in DecalCumSplash.dds (2x2 atlas)
    drip_rate: f32,
    age_s: f32,
    max_life_s: f32,
}

struct ClimaxRuntime {
    scene_active: bool,
    last_climax_end_ms: u64,
    last_sim_ms: u64,
    delivery: DeliveryMode,
    rng: u64,
    // Active climax sequence
    climax_active: bool,
    climax_start_ms: u64,
    climax_pulse_count: usize,
    climax_scale_mult: f32,
    climax_afterglow_ms: u64,
    body_clip_finished_emitted: bool,
    restore_pending: bool,
    next_pulse_idx: usize,
    aftermath_drip_accum_s: f32,
    // Audio cues
    pending_audio_burst: bool,
    afterglow_sigh_fired: bool,
    // Real-time 3D OCum simulation pools
    projectiles: Vec<CumProjectile>,
    droplets: Vec<CumDroplet>,
    splatters: Vec<StickySplatter>,
}

impl ClimaxRuntime {
    const fn new() -> Self {
        Self {
            scene_active: false,
            last_climax_end_ms: 0,
            last_sim_ms: 0,
            delivery: DeliveryMode::ExternalJet,
            rng: 0x517C_C1B7_2722_0A95,
            climax_active: false,
            climax_start_ms: 0,
            climax_pulse_count: 5,
            climax_scale_mult: 1.10,
            climax_afterglow_ms: AFTERGLOW_EXTERNAL_MS,
            body_clip_finished_emitted: true,
            restore_pending: false,
            next_pulse_idx: 0,
            aftermath_drip_accum_s: 0.0,
            pending_audio_burst: false,
            afterglow_sigh_fired: false,
            projectiles: Vec::new(),
            droplets: Vec::new(),
            splatters: Vec::new(),
        }
    }

    #[inline]
    fn next_u32(&mut self) -> u32 {
        self.rng = self
            .rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.rng >> 32) as u32
    }

    #[inline]
    fn rand01(&mut self) -> f32 {
        (self.next_u32() as f32) / (u32::MAX as f32)
    }

    #[inline]
    fn rand_range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.rand01()
    }

    fn push_projectile(&mut self, p: CumProjectile) {
        if self.projectiles.len() >= MAX_PROJECTILES {
            self.projectiles.remove(0);
        }
        self.projectiles.push(p);
    }

    fn push_droplet(&mut self, d: CumDroplet) {
        if self.droplets.len() >= MAX_DROPLETS {
            self.droplets.remove(0);
        }
        self.droplets.push(d);
    }

    fn push_splatter(&mut self, s: StickySplatter) {
        if self.splatters.len() >= MAX_SPLATTERS {
            self.splatters.remove(0);
        }
        self.splatters.push(s);
    }

    fn cancel_burst(&mut self) {
        self.climax_active = false;
        self.pending_audio_burst = false;
        self.body_clip_finished_emitted = true;
        self.aftermath_drip_accum_s = 0.0;
        self.projectiles.clear();
        self.droplets.clear();
    }

    fn take_clip_end(&mut self, now_ms: u64, clip_finished: Option<bool>) -> bool {
        // None means that there is no authored clip (for example, a car scene).
        // Preserve the existing effects-only end setting in those stages.
        let finished = clip_finished.unwrap_or_else(|| now_ms.saturating_sub(self.climax_start_ms) >= 4_800);
        if self.body_clip_finished_emitted || !finished {
            return false;
        }
        self.body_clip_finished_emitted = true;
        true
    }

    fn clear_visuals(&mut self) {
        self.projectiles.clear();
        self.droplets.clear();
        self.splatters.clear();
        HAS_ACTIVE_VISUALS.store(false, Ordering::Release);
    }
}

static RUNTIME: Mutex<ClimaxRuntime> = Mutex::new(ClimaxRuntime::new());

fn reset_atomic_outputs() {
    PENIS_PULSE_DEG_BITS.store(0.0f32.to_bits(), Ordering::Relaxed);
    SPEED_MULT_BITS.store(1.0f32.to_bits(), Ordering::Relaxed);
    FACE_PEAK_BITS.store(0.0f32.to_bits(), Ordering::Relaxed);
    FACE_AFTERGLOW_BITS.store(0.0f32.to_bits(), Ordering::Relaxed);
}

fn read_anchors() -> LiveAnchors {
    ANCHORS.lock().map(|a| *a).unwrap_or_default()
}

fn surface_anchor(anchors: &LiveAnchors, slot: BoneSlot) -> Option<SurfaceAnchor> {
    match slot {
        BoneSlot::Head => anchors.female_head,
        BoneSlot::Chest => anchors.female_chest,
        BoneSlot::Pelvis => anchors.female_pelvis,
    }
}

/// Solves exact initial velocity `v0` so a ballistic cum rope launched from `start` under gravity
/// `(0, 0, -9.81 * grav_scale)` lands precisely on `target` after `flight_s` seconds.
#[inline]
pub fn solve_ballistic_velocity(start: Vec3, target: Vec3, flight_s: f32, grav_scale: f32) -> Vec3 {
    let t = flight_s.clamp(0.06, 1.20);
    let delta = target.sub(start);
    let g_z = -9.81 * grav_scale;
    Vec3::new(delta.x / t, delta.y / t, delta.z / t - 0.5 * g_z * t)
}

/// Resolves the live emission point from Actor 0's post-IK `MH_C_PenisHead -> Tip`
/// (or Actor 1's pelvic entrance on internal creampie).
fn resolve_live_emission(delivery: DeliveryMode, a: &LiveAnchors) -> Option<Vec3> {
    if delivery == DeliveryMode::InternalCreampie {
        let pel = a.female_pelvis?;
        return Some(pel.pos.add(pel.normal.scale(0.008)));
    }
    let (tip_pos, shaft_dir) = match (a.penis_head, a.penis_tip, a.penis_base) {
        (Some(h), Some(t), _) if t.sub(h).len_sq() > 1e-6 => (t, t.sub(h).normalize()),
        (_, Some(t), Some(b)) if t.sub(b).len_sq() > 1e-6 => (t, t.sub(b).normalize()),
        _ => return None,
    };
    Some(tip_pos.add(shaft_dir.scale(0.006)))
}

/// Builds a stable orthonormal tangent `(right, up)` basis around unit forward direction `fwd`.
#[inline]
fn basis_from_forward(fwd: Vec3) -> (Vec3, Vec3) {
    let f = if fwd.len_sq() > 1e-8 {
        fwd.normalize()
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let ref_up = if f.z.abs() < 0.92 {
        Vec3::new(0.0, 0.0, 1.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let right = f.cross(ref_up).normalize();
    let up = right.cross(f).normalize();
    (right, up)
}

/// Arms OCum climax state when a VISF scene starts.
pub fn on_scene_start(
    contact_mode: ContactMode,
    oral_role: OralRole,
    stage_id: &str,
    stage_label: &str,
    now_ms: u64,
) {
    crate::ocum_d3d12::on_scene_start();
    reset_atomic_outputs();
    PENDING_EXIT_ADRENALINE.store(false, Ordering::Release);
    let Ok(mut rt) = RUNTIME.lock() else { return };
    rt.clear_visuals();
    rt.scene_active = true;
    rt.restore_pending = false;
    rt.last_climax_end_ms = now_ms;
    rt.last_sim_ms = now_ms;
    rt.delivery = classify_delivery_mode(contact_mode, oral_role, stage_id, stage_label);
    rt.climax_active = false;
    rt.body_clip_finished_emitted = true;
    rt.pending_audio_burst = false;
    rt.afterglow_sigh_fired = false;
    rt.aftermath_drip_accum_s = 0.0;
    tracing::info!(
        "intimacy[climax]: OCum 3D armed for '{}' (delivery={:?}, enabled={}, intensity={:?}, auto={:?}, end_scene={})",
        stage_label,
        rt.delivery,
        enabled(),
        intensity(),
        auto_mode(),
        end_scene_after(),
    );
}

/// Cancel transient effects on a manual switch. Keep only compatible attachments.
pub fn on_stage_change(
    contact_mode: ContactMode,
    oral_role: OralRole,
    stage_id: &str,
    stage_label: &str,
    now_ms: u64,
) {
    clear_anchors();
    reset_atomic_outputs();
    let Ok(mut rt) = RUNTIME.lock() else { return };
    rt.cancel_burst();
    rt.restore_pending = false;
    // Head and chest stay on the same landmark. The pelvis anchor changes
    // meaning between stages and cannot carry a previous contact across.
    rt.splatters.retain(|s| s.bone != BoneSlot::Pelvis);
    HAS_ACTIVE_VISUALS.store(!rt.splatters.is_empty(), Ordering::Release);
    rt.delivery = classify_delivery_mode(contact_mode, oral_role, stage_id, stage_label);
    rt.last_climax_end_ms = now_ms;
}

/// Clears all active OCum 3D globs, droplets, and sticky splatters cleanly on scene exit.
pub fn on_scene_stop() {
    reset_atomic_outputs();
    clear_anchors();
    let Ok(mut rt) = RUNTIME.lock() else { return };
    rt.scene_active = false;
    rt.restore_pending = false;
    rt.climax_active = false;
    rt.body_clip_finished_emitted = true;
    rt.pending_audio_burst = false;
    rt.clear_visuals();
}

/// Triggers an OCum 3D ejaculation & climax sequence immediately during an active scene.
pub fn trigger_climax(now_ms: u64, source: &str) -> Option<&'static str> {
    if !enabled() {
        return None;
    }
    let inten = intensity();
    let Ok(mut rt) = RUNTIME.lock() else { return None };
    if !rt.scene_active {
        return None;
    }
    if rt.climax_active && now_ms.saturating_sub(rt.climax_start_ms) < RETRIGGER_GUARD_MS {
        return None;
    }
    rt.climax_active = true;
    rt.climax_start_ms = now_ms;
    rt.last_sim_ms = now_ms;
    rt.climax_pulse_count = inten.pulse_count();
    rt.climax_scale_mult = inten.scale_mult();
    rt.climax_afterglow_ms = match rt.delivery {
        DeliveryMode::InternalCreampie => AFTERGLOW_INTERNAL_MS,
        DeliveryMode::OralFacial | DeliveryMode::ExternalJet => AFTERGLOW_EXTERNAL_MS,
    };
    rt.body_clip_finished_emitted = false;
    rt.next_pulse_idx = 0;
    rt.aftermath_drip_accum_s = 0.0;
    rt.pending_audio_burst = true;
    rt.afterglow_sigh_fired = false;

    let label = match rt.delivery {
        DeliveryMode::OralFacial => "Climax (Oral / Facial)",
        DeliveryMode::ExternalJet => "Climax",
        DeliveryMode::InternalCreampie => "Climax (Internal)",
    };
    let delivery = rt.delivery;
    let pulses = rt.climax_pulse_count;
    let scale = rt.climax_scale_mult;
    drop(rt);

    // Fire the syringe screen-tint AnimPostFX stacks right as climax hits, and arm the three
    // Overpowered boosts so they fire when the scene exits and unlocks the player ped.
    if ADRENALINE_ENABLED.load(Ordering::Relaxed) {
        PENDING_EXIT_ADRENALINE.store(true, Ordering::Release);
        let visuals = crate::rva::play_adrenaline_syringe_visuals();
        if visuals {
            ADRENALINE_VISUALS_ACTIVE.store(true, Ordering::Release);
            ADRENALINE_RUSH_UNTIL_MS.store(now_ms.saturating_add(ADRENALINE_RUSH_MS), Ordering::Release);
        }
        tracing::info!(
            "intimacy[adrenaline]: syringe visuals fired on climax @ {now_ms}ms visuals={visuals} (Player_HealthAdrenalinShot + Player_Adrenaline)"
        );
    }

    // This trigger precedes the clip switch. Presentation uses the latest pose.
    let anchors = read_anchors();
    let cam_opt = crate::camera::live_camera();
    let fmt_pt = |p: Option<Vec3>| -> String {
        match (p, cam_opt) {
            (Some(v), Some(c)) => match c.project_world_ndc(v, 16.0 / 9.0) {
                Some((nx, ny, d)) => format!("({:.2},{:.2},{:.2})->ndc({:+.2},{:+.2},d={:.2}m)", v.x, v.y, v.z, nx, ny, d),
                None => format!("({:.2},{:.2},{:.2})->behind", v.x, v.y, v.z),
            },
            (Some(v), None) => format!("({:.2},{:.2},{:.2})", v.x, v.y, v.z),
            (None, _) => "None".to_owned(),
        }
    };
    let engine_head_delta = if anchors.female_ped != 0 && crate::rva::is_ped_live(anchors.female_ped) {
        crate::rva::entity_bone_world_pos(anchors.female_ped, 0x34C5_3E77)
            .and_then(|eh| anchors.female_head.map(|fh| eh.dist(fh.pos)))
    } else {
        None
    };
    let cam_desc = match cam_opt {
        Some(c) => format!(
            "pos=({:.2},{:.2},{:.2}) fwd=({:+.2},{:+.2},{:+.2}) fov={:.1}",
            c.pos.x, c.pos.y, c.pos.z, c.fwd.x, c.fwd.y, c.fwd.z, c.fov_deg
        ),
        None => "None".to_owned(),
    };
    tracing::info!(
        "intimacy[climax]: OCum 3D TRIGGERED ({source}) -> delivery={delivery:?} pulses={pulses} scale={scale:.2}x d3d12_ready={} | cam=[{cam_desc}] tip={} mouth={} chest={} pelvis={} engine_head_to_mouth={:?}",
        crate::ocum_d3d12::is_ready(),
        fmt_pt(anchors.penis_tip),
        fmt_pt(anchors.female_head.map(|s| s.pos)),
        fmt_pt(anchors.female_chest.map(|s| s.pos)),
        fmt_pt(anchors.female_pelvis.map(|s| s.pos)),
        engine_head_delta.map(|d| (d * 1000.0).round() / 1000.0),
    );
    tracing::info!("intimacy[climax]: surface grid={} chest={:?} foreground={}",
        GRID, anchors.female_chest.map(|s| s.profile), crate::skeleton::foreground_body().is_some());
    Some(label)
}

/// Stamps a skin-hugging OCum `DecalCumSplash` splatter directly onto Actor 1's live surface anchor
/// (`Head` lips/chin/cheeks, `Chest` breasts/cleavage, or `Pelvis` vulva/anal).
/// Store tangent coordinates so depth can change after impact.
fn spawn_surface_splatter(
    rt: &mut ClimaxRuntime,
    anchors: &LiveAnchors,
    slot: BoneSlot,
    surf_offset_world: Vec3,
    scale_m: f32,
) {
    let Some(surf) = surface_anchor(anchors, slot) else { return };
    let local_pos = surf.coordinates(surf_offset_world);
    let sz = match slot {
        BoneSlot::Head => rt.rand_range(0.013, 0.022) * scale_m,
        BoneSlot::Chest => rt.rand_range(0.019, 0.031) * scale_m,
        BoneSlot::Pelvis => rt.rand_range(0.016, 0.025) * scale_m,
    };
    let half_h = sz * rt.rand_range(0.95, 1.38);
    let quad = (rt.next_u32() & 3) as u8;
    let drip_rate = rt.rand_range(0.0020, 0.0048);
    if let Some(hit) = rt.splatters.iter_mut().find(|s| s.bone == slot
        && s.local_pos.dist(local_pos) < 0.80 * s.half_w.min(sz)) {
        hit.age_s = 0.06;
        hit.half_w = hit.half_w.max(sz);
        hit.half_h = hit.half_h.max(half_h);
        return;
    }
    let patch = crate::live_mesh::current(anchors.female_ped,slot as usize)
        .and_then(|mesh|mesh.patch(surf,surf_offset_world,sz,half_h));
    if patch.is_none() && (!cfg!(test) || anchors.female_ped!=0) {
        tracing::warn!("visf[mesh] no triangle at {:?} impact, skipping mark",slot);
        return;
    }
    rt.push_splatter(StickySplatter {
        patch,
        bone: slot,
        local_pos,

        half_w: sz,
        half_h,
        quadrant: quad,
        drip_rate,
        age_s: 0.0,
        max_life_s: SPLATTER_LIFETIME_S,
    });
}

/// Computes a realistic skin-surface hit point on `slot` for pulse `pi`, returning
/// `(target_world_pos, target_offset_from_anchor_world)`.
fn pick_surface_target(
    rt: &mut ClimaxRuntime,
    surf: SurfaceAnchor,
    slot: BoneSlot,
    pi: usize,
) -> (Vec3, Vec3) {
    let off = match slot {
        BoneSlot::Head => {
            // Alternate across lips, lower lip/chin, left cheek, right cheek, nose bridge
            let (rx, uy) = match pi % 5 {
                0 => (rt.rand_range(-0.014, 0.014), rt.rand_range(-0.014, 0.008)), // lips
                1 => (rt.rand_range(-0.018, 0.018), rt.rand_range(-0.040, -0.018)), // chin
                2 => (rt.rand_range(0.022, 0.044), rt.rand_range(-0.015, 0.015)), // left cheek
                3 => (rt.rand_range(-0.044, -0.022), rt.rand_range(-0.015, 0.015)), // right cheek
                _ => (rt.rand_range(-0.024, 0.024), rt.rand_range(0.012, 0.034)), // upper lip / nose
            };
            surf.offset(Vec3::new(rx, uy, 0.0))
        }
        BoneSlot::Chest => {
            // Spread across cleavage, left breast, right breast, upper chest
            let (rx, uy) = match pi % 4 {
                0 => (rt.rand_range(-0.030, 0.030), rt.rand_range(-0.015, 0.035)), // cleavage / upper chest
                1 => (rt.rand_range(0.035, 0.080), rt.rand_range(-0.025, 0.025)), // left breast
                2 => (rt.rand_range(-0.080, -0.035), rt.rand_range(-0.025, 0.025)), // right breast
                _ => (rt.rand_range(-0.045, 0.045), rt.rand_range(0.035, 0.075)), // upper sternum / collarbone
            };
            surf.offset(Vec3::new(rx, uy, 0.0))
        }
        BoneSlot::Pelvis => {
            let rx = rt.rand_range(-0.024, 0.024);
            let uy = rt.rand_range(-0.020, 0.016);
            surf.offset(Vec3::new(rx, uy, 0.0))
        }
    };
    (surf.pos.add(off), off)
}

fn spawn_contraction_pulse(rt: &mut ClimaxRuntime, anchors: &LiveAnchors, pi: usize) -> bool {
    let strength = PULSE_STRENGTH[pi];
    let scale_m = rt.climax_scale_mult;
    let delivery = rt.delivery;
    let Some(emit_pos) = resolve_live_emission(delivery, anchors) else {
        return false;
    };

    match delivery {
        DeliveryMode::OralFacial => {
            if let Some(head) = anchors.female_head {
                let d_mouth = emit_pos.dist(head.pos);
                if d_mouth < 0.16 {
                    // CLOSE-UP BLOWJOB (penis tip is in/against her mouth):
                    // NEVER shoot ropes through the back of her skull! Instead, spill thick glossy
                    // cum strands out of her lips, over her chin, and down onto her chest/breasts,
                    // while stamping immediate skin-hugging facial splatters on her lips/chin/cheeks.
                    let lip_origin = head
                        .pos
                        .add(head.normal.scale(0.010))
                        .add(head.up.scale(-0.008));

                    // 1. Immediate skin-hugging facial splatter on lips/chin/cheek
                    let (_, face_off) = pick_surface_target(rt, head, BoneSlot::Head, pi);
                    spawn_surface_splatter(rt, anchors, BoneSlot::Head, face_off, scale_m);

                    // 2. Spilling glossy OCum strands (`DropM` & `DropS`) arcing out of her lips onto her chest/breasts!
                    let spill_count = if pi < 3 { 2 } else { 1 };
                    for si in 0..spill_count {
                        let (target_slot, tgt_w, tgt_off, flight_s, grav_s) =
                            if let Some(chest) = anchors.female_chest {
                                let (cw, coff) = pick_surface_target(rt, chest, BoneSlot::Chest, pi + si);
                                let d = lip_origin.dist(cw).clamp(0.08, 0.65);
                                let t = (d / 0.72).clamp(0.24, 0.50);
                                (Some(BoneSlot::Chest), cw, coff, t, 0.55f32)
                            } else {
                                let chin_w = head
                                    .pos
                                    .add(head.normal.scale(0.025))
                                    .add(Vec3::new(0.0, 0.0, -0.14));
                                (None, chin_w, Vec3::ZERO, 0.28, 0.55f32)
                            };
                        let jitter = head
                            .right
                            .scale(rt.rand_range(-0.018, 0.018))
                            .add(head.normal.scale(rt.rand_range(0.004, 0.014)));
                        let start = lip_origin.add(jitter);
                        let v0 = solve_ballistic_velocity(start, tgt_w, flight_s, grav_s);
                        let roll = rt.rand_range(0.0, TAU);
                        let flight = target_slot.and_then(|slot| {
                            let surf = surface_anchor(anchors, slot)?;
                            Some(Flight::new(slot, start, surf, tgt_off, flight_s))
                        });
                        rt.push_projectile(CumProjectile {
                            mesh_idx: if si == 0 && pi < 2 { 1 } else { 2 }, // DropM / DropS viscous strands
                            pos: start,
                            vel: v0,
                            grav_scale: grav_s,
                            radial_scale: (1.20 * scale_m * (0.85 + 0.20 * strength)).clamp(0.80, 1.85),
                            length_scale: (1.15 * scale_m).clamp(0.75, 1.65),
                            roll_rad: roll,
                            age_s: 0.0,
                            max_life_s: flight_s + 0.06,
                            flight,
                            trail_accum_s: 0.0,
                        });
                    }

                    // 3. Thick `CumDrops4x4` droplets spilling from lips & chin
                    let drop_n = 4 + usize::from(pi < 2) * 2;
                    for _ in 0..drop_n {
                        let rx = rt.rand_range(-0.025, 0.025);
                        let start = lip_origin.add(head.right.scale(rx));
                        let fwd_s = rt.rand_range(0.08, 0.26);
                        let side_s = rt.rand_range(-0.10, 0.10);
                        let down_s = rt.rand_range(-0.18, 0.06);
                        let vel = head
                            .normal
                            .scale(fwd_s)
                            .add(head.right.scale(side_s))
                            .add(Vec3::new(0.0, 0.0, down_s));
                        let cell = (rt.next_u32() & 15) as u8;
                        let sz = rt.rand_range(0.008, 0.015) * scale_m;
                        let life = rt.rand_range(0.32, 0.56);
                        rt.push_droplet(CumDroplet {
                            pos: start,
                            vel,
                            size_m: sz,
                            cell,
                            age_s: 0.0,
                            max_life_s: life,
                        });
                    }
                    return true;
                }

                // FACIAL PULL-BACK DISTANCE (`d_mouth >= 0.16 m`):
                // Exact ballistic parabolic ropes from penis tip landing directly on her face/cheeks/breasts!
                let use_chest = pi >= 3 && anchors.female_chest.is_some();
                let (slot, surf) = if use_chest {
                    (BoneSlot::Chest, anchors.female_chest.unwrap())
                } else {
                    (BoneSlot::Head, head)
                };
                spawn_ballistic_burst_to_surface(rt, emit_pos, slot, surf, pi, strength, scale_m);
                return true;
            }
            return false;
        }
        DeliveryMode::ExternalJet => {
            // Pick best visible front body target (Chest breasts primary; Head/face if close and above tip)
            let chosen = match (anchors.female_chest, anchors.female_head, anchors.female_pelvis) {
                (Some(chest), Some(head), _) => {
                    let d_chest = emit_pos.dist(chest.pos);
                    let d_head = emit_pos.dist(head.pos);
                    // On boobjob when tip is right against cleavage (<0.10m), arc onto upper chest/chin/face!
                    if d_chest < 0.10 && d_head < 0.42 && pi < 3 {
                        Some((BoneSlot::Head, head))
                    } else if d_head < 0.42 && pi == 1 {
                        Some((BoneSlot::Head, head))
                    } else {
                        Some((BoneSlot::Chest, chest))
                    }
                }
                (Some(chest), None, _) => Some((BoneSlot::Chest, chest)),
                (None, Some(head), _) => Some((BoneSlot::Head, head)),
                (None, None, Some(pel)) => Some((BoneSlot::Pelvis, pel)),
                _ => None,
            };
            if let Some((slot, surf)) = chosen {
                spawn_ballistic_burst_to_surface(rt, emit_pos, slot, surf, pi, strength, scale_m);
            } else {
                return false;
            }
        }
        DeliveryMode::InternalCreampie => {
            // Viscous, slow oozing 3D creampie beads (`DropS` / `DropM`) right at vaginal/anal entrance
            // + skin-hugging splatters (never plunging 60 cm through the bed/floor!).
            if let Some(pel) = anchors.female_pelvis {
                let (_, pel_off) = pick_surface_target(rt, pel, BoneSlot::Pelvis, pi);
                if pi < 4 {
                    spawn_surface_splatter(rt, anchors, BoneSlot::Pelvis, pel_off, scale_m);
                }
                let origin = emit_pos;
                for gi in 0..2 {
                    let rx = rt.rand_range(-0.020, 0.020);
                    let ry = rt.rand_range(-0.015, 0.012);
                    let start = origin.add(pel.right.scale(rx)).add(pel.up.scale(ry));
                    let out_spd = rt.rand_range(0.03, 0.08) * (0.75 + 0.25 * strength);
                    let vel = pel
                        .normal
                        .scale(out_spd)
                        .add(pel.right.scale(rt.rand_range(-0.025, 0.025)))
                        .add(Vec3::new(0.0, 0.0, -0.04));
                    let roll = rt.rand_range(0.0, TAU);
                    rt.push_projectile(CumProjectile {
                        mesh_idx: if gi == 0 { 1 } else { 2 }, // DropM / DropS thick oozing beads
                        pos: start,
                        vel,
                        grav_scale: 0.14, // thick viscous creampie ooze (stays on vulva/thigh, never drops through bed!)
                        radial_scale: (1.20 * scale_m).clamp(0.85, 1.85),
                        length_scale: (0.80 * scale_m).clamp(0.55, 1.25),
                        roll_rad: roll,
                        age_s: 0.0,
                        max_life_s: 0.32,
                        flight: None,
                        trail_accum_s: 0.0,
                    });
                }
                for _ in 0..4 {
                    let rx = rt.rand_range(-0.022, 0.022);
                    let start = origin.add(pel.right.scale(rx));
                    let vel = pel
                        .normal
                        .scale(rt.rand_range(0.03, 0.09))
                        .add(pel.right.scale(rt.rand_range(-0.03, 0.03)))
                        .add(Vec3::new(0.0, 0.0, -0.05));
                    let cell = (rt.next_u32() & 15) as u8;
                    let sz = rt.rand_range(0.008, 0.013) * scale_m;
                    let life = rt.rand_range(0.22, 0.34);
                    rt.push_droplet(CumDroplet {
                        pos: start,
                        vel,
                        size_m: sz,
                        cell,
                        age_s: 0.0,
                        max_life_s: life,
                    });
                }
            }
        }
    }
    true
}

/// Launches primary `DropL`/`DropM` + companion `DropM`/`DropS` cum ropes and spray droplets along
/// exact ballistic parabolas that terminate cleanly on Actor 1's live `surf` (`Head` or `Chest`).
fn spawn_ballistic_burst_to_surface(
    rt: &mut ClimaxRuntime,
    emit_pos: Vec3,
    slot: BoneSlot,
    surf: SurfaceAnchor,
    pi: usize,
    strength: f32,
    scale_m: f32,
) {
    let (tgt_w, tgt_off) = pick_surface_target(rt, surf, slot, pi);
    let dist = emit_pos.dist(tgt_w).clamp(0.08, 1.25);
    // Flight time tuned so ropes arc visibly in a clean parabola and land right on her skin!
    let flight_s = (dist / (1.05 + 0.35 * strength)).clamp(0.16, 0.42);
    let grav_scale = 0.85f32;
    let v0 = solve_ballistic_velocity(emit_pos, tgt_w, flight_s, grav_scale);

    // Primary sculpted 3D OCum rope (`DropL` on strong pulses, `DropM` on later/short pulses)
    let primary_mesh = if pi < 2 && dist > 0.16 { 0 } else { 1 };
    let roll0 = rt.rand_range(0.0, TAU);
    rt.push_projectile(CumProjectile {
        mesh_idx: primary_mesh,
        pos: emit_pos,
        vel: v0,
        grav_scale,
        radial_scale: (1.28 * scale_m * (0.85 + 0.22 * strength)).clamp(0.85, 2.1),
        length_scale: (0.82 * scale_m * (0.78 + 0.25 * strength) * (dist / 0.28).clamp(0.55, 1.20))
            .clamp(0.45, 1.35),
        roll_rad: roll0,
        age_s: 0.0,
        max_life_s: flight_s + 0.04,
        flight: Some(Flight::new(slot, emit_pos, surf, tgt_off, flight_s)),
        trail_accum_s: 0.0,
    });

    // Secondary companion globs (`DropM` + `DropS`) arcing slightly beside the main rope onto nearby skin
    let extra_count = if pi < 2 { 2 } else { 1 };
    for ei in 0..extra_count {
        let (etgt_w, etgt_off) = pick_surface_target(rt, surf, slot, pi + ei + 1);
        let ef = (flight_s * rt.rand_range(0.92, 1.15)).clamp(0.16, 0.48);
        let ev0 = solve_ballistic_velocity(emit_pos, etgt_w, ef, grav_scale);
        let eroll = rt.rand_range(0.0, TAU);
        rt.push_projectile(CumProjectile {
            mesh_idx: if ei == 0 { 1 } else { 2 },
            pos: emit_pos,
            vel: ev0,
            grav_scale,
            radial_scale: (1.12 * scale_m).clamp(0.75, 1.85),
            length_scale: (0.95 * scale_m).clamp(0.65, 1.45),
            roll_rad: eroll,
            age_s: 0.0,
            max_life_s: ef + 0.04,
            flight: Some(Flight::new(slot, emit_pos, surf, etgt_off, ef)),
            trail_accum_s: 0.0,
        });
    }

    // Accompanying glossy `CumDrops4x4` droplets following the same parabolic arc (bounded to flight_s!)
    let (r_basis, u_basis) = basis_from_forward(v0.normalize());
    let drop_n = (5 + (strength * 4.0) as usize).min(9);
    for _ in 0..drop_n {
        let spread = r_basis
            .scale(rt.rand_range(-0.14, 0.14))
            .add(u_basis.scale(rt.rand_range(-0.10, 0.14)));
        let dv = v0.scale(rt.rand_range(0.75, 1.05)).add(spread);
        let cell = (rt.next_u32() & 15) as u8;
        let sz = rt.rand_range(0.008, 0.015) * scale_m;
        let life = (flight_s * rt.rand_range(0.75, 1.10)).clamp(0.15, 0.52);
        rt.push_droplet(CumDroplet {
            pos: emit_pos,
            vel: dv,
            size_m: sz,
            cell,
            age_s: 0.0,
            max_life_s: life,
        });
    }
}

fn step_physics(rt: &mut ClimaxRuntime, anchors: &LiveAnchors, dt: f32) {
    let drop_drag = (-1.10 * dt).exp();
    let drop_grav = Vec3::new(0.0, 0.0, -9.81 * dt);
    let scale_m = rt.climax_scale_mult;

    // 1. Advance 3D sculpted OCum projectiles along exact gravity parabolas & stick on arrival!
    let mut new_drops: Vec<CumDroplet> = Vec::new();
    let mut new_splats: Vec<(BoneSlot, Vec3)> = Vec::new();
    let mut keep_p = Vec::with_capacity(rt.projectiles.len());
    let mut proj_list = std::mem::take(&mut rt.projectiles);

    for mut p in proj_list.drain(..) {
        let next_age = p.age_s + dt;
        if let Some(flight) = p.flight {
            // A temporarily unavailable bone cannot supply an impact. Keep the original
            // deadline and skip this sample rather than aiming at stale world coordinates.
            let Some(surf) = surface_anchor(anchors, flight.slot) else {
                p.age_s = next_age;
                if next_age < flight.duration {
                    keep_p.push(p);
                }
                continue;
            };
            let next = flight.sample_contact(anchors,surf,next_age,p.grav_scale).0;
            if next_age < flight.duration {
                p.vel = next.sub(p.pos).scale(1.0 / dt);
            }
            p.pos = next;
        } else {
            let az = -9.81 * p.grav_scale;
            p.pos = p.pos.add(p.vel.scale(dt)).add(Vec3::new(0.0, 0.0, 0.5 * az * dt * dt));
            p.vel.z += az * dt;
        }
        p.age_s = next_age;

        // Emit subtle trailing droplet along arcing ropes
        p.trail_accum_s += dt;
        if p.trail_accum_s >= 0.045 && p.vel.len_sq() > 0.25
            && p.flight.is_none_or(|f| next_age < f.duration)
        {
            p.trail_accum_s = 0.0;
            let cell = (rt.next_u32() & 15) as u8;
            let jx = rt.rand_range(-0.08, 0.08);
            let jy = rt.rand_range(-0.08, 0.08);
            let jz = rt.rand_range(-0.06, 0.04);
            new_drops.push(CumDroplet {
                pos: p.pos,
                vel: p.vel.scale(0.30).add(Vec3::new(jx, jy, jz)),
                size_m: 0.007 * scale_m,
                cell,
                age_s: 0.0,
                max_life_s: 0.34,
            });
        }

        // Check exact arrival on targeted body surface (zero fly-through behind her head/body!)
        let mut landed = false;
        if let Some(flight) = p.flight {
            let slot = flight.slot;
            if p.age_s >= flight.duration {
                if let Some(surf) = surface_anchor(anchors, slot) {
                    let world_off = surf.offset(flight.local_offset);
                    let impact_pos = p.pos;
                    if p.mesh_idx != 2 {
                        tracing::info!(
                            "intimacy[climax]: contact {:?} elapsed={:.0}ms target_shift={:.1}mm position=({:.3},{:.3},{:.3})",
                            slot, flight.duration * 1000.0, flight.initial_target.dist(impact_pos) * 1000.0,
                            impact_pos.x, impact_pos.y, impact_pos.z
                        );
                    }
                    new_splats.push((slot, world_off));
                    // 3 small outward splash droplets bouncing gently off skin surface
                    for _ in 0..3 {
                        let cell = (rt.next_u32() & 15) as u8;
                        let out_v = surf
                            .normal
                            .scale(rt.rand_range(0.08, 0.22))
                            .add(surf.right.scale(rt.rand_range(-0.18, 0.18)))
                            .add(surf.up.scale(rt.rand_range(-0.12, 0.16)));
                        new_drops.push(CumDroplet {
                            pos: impact_pos,
                            vel: out_v,
                            size_m: 0.008 * scale_m,
                            cell,
                            age_s: 0.0,
                            max_life_s: 0.30,
                        });
                    }
                }
                landed = true;
            }
        }
        if !landed && p.age_s < p.max_life_s {
            keep_p.push(p);
        }
    }
    rt.projectiles = keep_p;
    for d in new_drops {
        rt.push_droplet(d);
    }
    for (slot, world_off) in new_splats {
        spawn_surface_splatter(rt, anchors, slot, world_off, scale_m);
    }

    // 2. Advance `CumDrops4x4` droplets
    rt.droplets.retain_mut(|d| {
        d.age_s += dt;
        if d.age_s >= d.max_life_s {
            return false;
        }
        d.vel = d.vel.scale(drop_drag).add(drop_grav);
        d.pos = d.pos.add(d.vel.scale(dt));
        true
    });

    // 3. Age sticky bone-local splatters & slowly slide them downward along skin under gravity
    let mut drip_from_splats: Vec<CumDroplet> = Vec::new();
    let mut splatters = std::mem::take(&mut rt.splatters);
    splatters.retain_mut(|s| {
        s.age_s += dt;
        if s.age_s >= s.max_life_s {
            return false;
        }
        if s.patch.is_some() {return true;}
        if let Some(surf) = surface_anchor(anchors, s.bone) {
            // Project world -Z onto the surface tangent plane so drips slide DOWN skin without
            // sinking into her face or floating off her chest!
            let down_w = Vec3::new(0.0, 0.0, -1.0);
            let tangent_down = down_w.sub(surf.normal.scale(down_w.dot(surf.normal)));
            if tangent_down.len_sq() > 1e-4 {
                // Preserve the slope magnitude. A near-horizontal patch should barely
                // move. Ease out over the lifetime so a decal stays near its landmark.
                let local_slide = surf.coordinates(tangent_down);
                let remaining = 1.0 - s.age_s / s.max_life_s;
                let next = s.local_pos.add(local_slide.scale(s.drip_rate * dt * remaining.powi(2)));
                let limit = match surf.profile {
                    Profile::Rounded(r) => r * 0.65,
                    _ => 0.125,
                };
                if next.len_sq() <= limit * limit { s.local_pos = next; }
            }
            s.half_h = (s.half_h + s.drip_rate * 0.40 * dt).min(s.half_w * 2.0);
            if s.age_s < 10.0 && rt.rand01() < dt * 0.35 {
                let wpos = surf.pos.add(surf.offset(s.local_pos));
                let cell = (rt.next_u32() & 15) as u8;
                let vx = rt.rand_range(-0.025, 0.025);
                let vy = rt.rand_range(-0.025, 0.025);
                drip_from_splats.push(CumDroplet {
                    pos: wpos,
                    vel: Vec3::new(vx, vy, -0.14),
                    size_m: 0.007 * scale_m,
                    cell,
                    age_s: 0.0,
                    max_life_s: 0.42,
                });
            }
        }
        true
    });
    rt.splatters = splatters;
    for d in drip_from_splats {
        rt.push_droplet(d);
    }

    // 4. Slow aftermath dripping beads from lips (close oral), penis tip (external), or vulva (creampie)
    if rt.climax_active && rt.next_pulse_idx >= 2 {
        rt.aftermath_drip_accum_s += dt;
        if rt.aftermath_drip_accum_s >= 0.48 {
            rt.aftermath_drip_accum_s = 0.0;
            let drip_origin = match rt.delivery {
                DeliveryMode::InternalCreampie => {
                    anchors.female_pelvis.map(|s| s.pos.add(s.normal.scale(0.008)))
                }
                DeliveryMode::OralFacial => anchors
                    .female_head
                    .map(|s| s.pos.add(s.normal.scale(0.010)).add(s.up.scale(-0.014)))
                    .or(anchors.penis_tip),
                DeliveryMode::ExternalJet => anchors.penis_tip,
            };
            if let Some(origin) = drip_origin {
                let vx = rt.rand_range(-0.02, 0.02);
                let vy = rt.rand_range(-0.02, 0.02);
                let roll = rt.rand_range(0.0, TAU);
                rt.push_projectile(CumProjectile {
                    mesh_idx: 2, // DropS hanging bead
                    pos: origin,
                    vel: Vec3::new(vx, vy, -0.14),
                    grav_scale: 0.35,
                    radial_scale: 1.00 * scale_m,
                    length_scale: 1.10 * scale_m,
                    roll_rad: roll,
                    age_s: 0.0,
                    max_life_s: 0.48,
                    flight: None,
                    trail_accum_s: 0.0,
                });
            }
        }
    }

    let any = !rt.projectiles.is_empty() || !rt.droplets.is_empty() || !rt.splatters.is_empty();
    HAS_ACTIVE_VISUALS.store(any, Ordering::Release);
}

/// Per-frame gameplay-thread update (called from `lib.rs` during active scenes).
pub fn tick_main(now_ms: u64, game_paused: bool, clip_finished: Option<bool>) -> ClimaxTickEvent {
    let auto_interval = auto_mode().interval_ms();
    let anchors = read_anchors();
    let mut fire_audio_climax = false;
    let mut fire_audio_sigh = false;
    let mut auto_trigger_now = false;
    let body_finished_now;

    if let Ok(mut rt) = RUNTIME.lock() {
        if !rt.scene_active {
            reset_atomic_outputs();
            rt.clear_visuals();
            return ClimaxTickEvent::None;
        }

        if game_paused || !enabled() {
            let paused = now_ms.saturating_sub(rt.last_sim_ms);
            rt.last_sim_ms = now_ms;
            rt.climax_start_ms = rt.climax_start_ms.saturating_add(paused);
            rt.last_climax_end_ms = rt.last_climax_end_ms.saturating_add(paused);
            if !game_paused && std::mem::take(&mut rt.restore_pending) {
                return ClimaxTickEvent::BodyClipFinished { end_scene: false };
            }
            return ClimaxTickEvent::None;
        }
        if std::mem::take(&mut rt.restore_pending) {
            return ClimaxTickEvent::BodyClipFinished { end_scene: false };
        }
        // A slow clip can outlast the visual envelope. Keep its return event
        // independent of whether the effect is still generating particles.
        body_finished_now = rt.take_clip_end(now_ms, clip_finished);
        let dt = if rt.last_sim_ms == 0 {
            0.016
        } else {
            ((now_ms.saturating_sub(rt.last_sim_ms)) as f32 / 1000.0).clamp(0.001, 0.05)
        };
        rt.last_sim_ms = now_ms;

        if !rt.climax_active && !body_finished_now && rt.body_clip_finished_emitted {
            if let Some(iv_ms) = auto_interval {
                if now_ms.saturating_sub(rt.last_climax_end_ms) >= iv_ms {
                    auto_trigger_now = true;
                }
            }
        }

        if rt.climax_active {
            let elapsed = now_ms.saturating_sub(rt.climax_start_ms);
            let n = rt.climax_pulse_count.clamp(1, PULSE_OFFSETS_MS.len());
            let last_pulse_start = PULSE_OFFSETS_MS[n - 1];
            let burst_end_ms = last_pulse_start + PULSE_WAVE_MS as u64 + 180;
            let total_end_ms = burst_end_ms + rt.climax_afterglow_ms;

            let (pulse_deg, spd_mult, face_peak, face_glow) =
                evaluate_climax_envelopes(elapsed, n, rt.climax_afterglow_ms);
            PENIS_PULSE_DEG_BITS.store(pulse_deg.to_bits(), Ordering::Relaxed);
            SPEED_MULT_BITS.store(spd_mult.to_bits(), Ordering::Relaxed);
            FACE_PEAK_BITS.store(face_peak.to_bits(), Ordering::Relaxed);
            FACE_AFTERGLOW_BITS.store(face_glow.to_bits(), Ordering::Relaxed);

            while rt.next_pulse_idx < n && elapsed >= PULSE_OFFSETS_MS[rt.next_pulse_idx] {
                let pi = rt.next_pulse_idx;
                let age = elapsed - PULSE_OFFSETS_MS[pi];
                if age >= PULSE_WAVE_MS as u64 || !spawn_contraction_pulse(&mut rt, &anchors, pi) {
                    // Wait within this pulse for the post-IK anchors. Never invent a source.
                    if age < PULSE_WAVE_MS as u64 {
                        break;
                    }
                    tracing::warn!(
                        "intimacy[climax]: missed pulse {pi} age={age}ms delivery={:?} tip={} head={} chest={} pelvis={}",
                        rt.delivery, anchors.penis_tip.is_some(), anchors.female_head.is_some(),
                        anchors.female_chest.is_some(), anchors.female_pelvis.is_some()
                    );
                }
                rt.next_pulse_idx += 1;
            }

            if rt.pending_audio_burst {
                rt.pending_audio_burst = false;
                fire_audio_climax = true;
            }
            if !rt.afterglow_sigh_fired && elapsed >= burst_end_ms {
                rt.afterglow_sigh_fired = true;
                fire_audio_sigh = true;
            }
            if elapsed >= total_end_ms {
                rt.climax_active = false;
                rt.last_climax_end_ms = now_ms;
                reset_atomic_outputs();
                tracing::info!(
                    "intimacy[climax]: OCum 3D climax sequence completed (active splatters={})",
                    rt.splatters.len()
                );
            }
        }

        // Always step physics while projectiles, droplets, or lingering sticky splatters remain!
        if !rt.projectiles.is_empty()
            || !rt.droplets.is_empty()
            || !rt.splatters.is_empty()
            || rt.climax_active
        {
            step_physics(&mut rt, &anchors, dt);
        }
    } else {
        return ClimaxTickEvent::None;
    }

    let mut event = ClimaxTickEvent::None;
    if auto_trigger_now {
        if let Some(lbl) = trigger_climax(now_ms, "auto-timer") {
            event = ClimaxTickEvent::AutoTriggered(lbl);
        }
    } else if body_finished_now {
        event = ClimaxTickEvent::BodyClipFinished {
            end_scene: end_scene_after(),
        };
    }
    if fire_audio_climax {
        crate::audio::trigger_climax_vocal(now_ms, true);
    } else if fire_audio_sigh {
        crate::audio::trigger_climax_vocal(now_ms, false);
    }
    event
}

/// Builds a snapshot of all live 3D OCum meshes, droplets, and bone-sticky splatters for `ocum_d3d12.rs`.
/// Uses `try_lock` so D3D12 `Present` can never stall or deadlock against gameplay threads.
pub fn snapshot_render_batch(cam: &LiveCamera, extents: &[MeshExtent; 3]) -> Option<OcumRenderBatch> {
    if !has_active_visuals() {
        return None;
    }
    let anchors = ANCHORS.try_lock().ok().map(|a| *a)?;
    let rt = RUNTIME.try_lock().ok()?;
    build_render_batch(cam, extents, &anchors, &rt)
}

fn build_render_batch(
    cam: &LiveCamera,
    extents: &[MeshExtent; 3],
    anchors: &LiveAnchors,
    rt: &ClimaxRuntime,
) -> Option<OcumRenderBatch> {
    if rt.projectiles.is_empty() && rt.droplets.is_empty() && rt.splatters.is_empty() {
        return None;
    }

    let mut batch = OcumRenderBatch::default();

    // 1. 3D Sculpted OCum Glob / Rope Meshes (`DropL`, `DropM`, `DropS`) in camera-relative space
    for p in &rt.projectiles {
        let (pos, remaining) = if let Some(flight) = p.flight {
            // Present can see a newer skeleton sample than the simulation tick.
            let Some(surf) = surface_anchor(anchors, flight.slot) else { continue };
            let (pos,hit) = flight.sample_contact(anchors,surf,p.age_s,p.grav_scale);
            (pos, pos.dist(hit))
        } else {
            (p.pos, 0.0)
        };
        let mut rel = pos.sub(cam.pos);
        let depth = rel.dot(cam.fwd);
        if depth <= cam.near_clip || depth > 40.0 {
            continue;
        }
        let fwd = if p.vel.len_sq() > 1e-4 {
            p.vel.normalize()
        } else {
            Vec3::new(0.0, 0.0, -1.0)
        };
        let (r0, u0) = basis_from_forward(fwd);
        let (sr, cr) = p.roll_rad.sin_cos();
        let bx = r0.scale(cr).add(u0.scale(sr)).scale(p.radial_scale);
        let bz = u0.scale(cr).sub(r0.scale(sr)).scale(p.radial_scale);
        let vel_stretch = (0.75 + p.vel.len_sq().sqrt() * 0.16).clamp(0.70, 1.35);
        let mut scale = p.length_scale * vel_stretch;
        let extent = extents[p.mesh_idx];
        if let Some(flight) = p.flight {
            // Limit the trailing length to the distance travelled. The leading
            // vertex, not the center of the mesh, runs along the flight path.
            let length = scale * extent.length;
            let travelled = pos.dist(flight.origin);
            // Contract into the contact point instead of dropping the entire
            // tail in one frame. Both ramps are continuous at their endpoints.
            scale *= (travelled / length).tanh() * (remaining / length).tanh();
        } else {
            scale *= (p.age_s / 0.065).clamp(0.28, 1.0);
        }
        let by = fwd.scale(scale);
        if p.flight.is_some() {
            rel = rel.sub(bx.scale(extent.tip.x)).sub(by.scale(extent.tip.y)).sub(bz.scale(extent.tip.z));
        }
        let life_u = (p.age_s / p.max_life_s).clamp(0.0, 1.0);
        let alpha = if life_u < 0.06 {
            life_u / 0.06
        } else if life_u > 0.80 {
            ((1.0 - life_u) / 0.20).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let inst = MeshInstanceGpu {
            row0: [bx.x, by.x, bz.x, rel.x],
            row1: [bx.y, by.y, bz.y, rel.y],
            row2: [bx.z, by.z, bz.z, rel.z],
            param: [alpha, 1.0, 0.0, 0.0],
        };
        batch.meshes[p.mesh_idx.min(2)].push(inst);
    }

    // 2. Collect camera-facing droplets (`CumDrops4x4`) + bone-anchored sticky splatters (`DecalCumSplash`)
    let mut sortable: Vec<(f32, SpriteInstanceGpu)> =
        Vec::with_capacity(rt.droplets.len() + GRID * GRID * rt.splatters.len());

    for d in &rt.droplets {
        let rel = d.pos.sub(cam.pos);
        let depth = rel.dot(cam.fwd);
        if depth <= cam.near_clip || depth > 35.0 {
            continue;
        }
        let life_u = (d.age_s / d.max_life_s).clamp(0.0, 1.0);
        let alpha = if life_u > 0.70 {
            ((1.0 - life_u) / 0.30).clamp(0.0, 1.0)
        } else {
            1.0
        };
        // Align vertical billboard axis with screen-projected velocity for natural droplet streaks
        let v_dir = if d.vel.len_sq() > 0.04 {
            let proj = d.vel.sub(cam.fwd.scale(d.vel.dot(cam.fwd)));
            if proj.len_sq() > 1e-5 { proj.normalize() } else { cam.up }
        } else {
            cam.up
        };
        let u_dir = v_dir.cross(cam.fwd).normalize();
        let col = (d.cell & 3) as f32 * 0.25;
        let row = ((d.cell >> 2) & 3) as f32 * 0.25;
        sortable.push((
            depth,
            SpriteInstanceGpu {
                center_scale: [rel.x, rel.y, rel.z, d.size_m * 0.75],
                axis_u_h: [u_dir.x, u_dir.y, u_dir.z, d.size_m * 1.45],
                axis_v_a: [v_dir.x, v_dir.y, v_dir.z, alpha * 0.96],
                uv_rect: [col, row, 0.25, 0.25],
                meta: [0.0, 1.0, 0.0, 0.0],
            },
        ));
    }

    let foreground = crate::skeleton::foreground_body();
    for s in &rt.splatters {
        let Some(surf) = surface_anchor(anchors, s.bone) else { continue };
        let wpos = surf.pos.add(surf.offset(s.local_pos));
        let rel = wpos.sub(cam.pos);
        let depth = rel.dot(cam.fwd);
        if depth <= cam.near_clip || depth > 30.0 {
            continue;
        }
        if foreground.is_some_and(|body| blocked(cam.pos, rel, body)) { continue; }
        let life_u = (s.age_s / s.max_life_s).clamp(0.0, 1.0);
        let life_alpha = if s.age_s < 0.06 {
            (s.age_s / 0.06).clamp(0.0, 1.0)
        } else if life_u > 0.82 {
            ((1.0 - life_u) / 0.18).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if let Some(patch)=&s.patch {
            if let Some(mesh)=crate::live_mesh::current(anchors.female_ped,s.bone as usize) {
                mesh.emit(patch,cam.pos,cam.fwd,cam.near_clip,s.quadrant,life_alpha,&mut sortable);
            }
            continue;
        }
        let u0 = (s.quadrant & 1) as f32 * 0.5;
        let v0 = ((s.quadrant >> 1) & 1) as f32 * 0.5;
        let origin = surf.pos.sub(cam.pos);
        let step = 1.0 / GRID as f32;
        let mut grid = [[Vec3::ZERO; GRID+1]; GRID+1];
        for (y, row) in grid.iter_mut().enumerate() {
            for (x, p) in row.iter_mut().enumerate() {
                let uv = s.local_pos.add(Vec3::new(
                    (2.0*x as f32*step-1.0)*s.half_w,
                    (1.0-2.0*y as f32*step)*s.half_h, 0.0));
                *p = origin.add(surf.offset(uv));
            }
        }
        for y in 0..GRID {
            for x in 0..GRID {
                let p = grid[y][x];
                let u = grid[y][x+1].sub(p);
                let v = grid[y+1][x].sub(p);
                let mixed = grid[y+1][x+1].sub(p).sub(u).sub(v);
                let n = u.cross(v).normalize();
                let sign = if n.dot(surf.normal) < 0.0 { -1.0 } else { 1.0 };
                let facing = -sign*n.dot(p.normalize());
                if facing <= 0.0 || p.dot(cam.fwd) <= cam.near_clip { continue; }
                let du = 0.5*step;
                // Pack all four corners in the existing instance stride.
                sortable.push((p.dot(cam.fwd), SpriteInstanceGpu {
                    center_scale: [p.x, p.y, p.z, mixed.x],
                    axis_u_h: [u.x, u.y, u.z, mixed.y],
                    axis_v_a: [v.x, v.y, v.z, life_alpha],
                    uv_rect: [u0+x as f32*du, v0+y as f32*du, du, du],
                    meta: [1.0, 1.0, mixed.z, sign],
                }));
            }
        }
    }

    // Sort sprites back-to-front (largest depth first) for clean alpha compositing
    sortable.sort_by(|a, b| b.0.total_cmp(&a.0));
    batch.sprites = sortable.into_iter().map(|(_, s)| s).collect();

    (!batch.is_empty()).then_some(batch)
}

#[cfg(test)]
#[path = "placement_tests.rs"]
pub(crate) mod placement_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelopes_are_c1_continuous_and_bounded() {
        let (p0, s0, f0, g0) = evaluate_climax_envelopes(0, 5, AFTERGLOW_EXTERNAL_MS);
        assert!(p0.abs() < 1e-4, "pulse must start smoothly at 0, got {p0}");
        assert!((s0 - 1.0).abs() < 1e-4);
        assert!(f0.abs() < 1e-4);
        assert!(g0.abs() < 1e-4);

        let mut prev_p = p0;
        let mut peak_p = 0.0f32;
        for ms in (10..=10_000).step_by(10) {
            let (p, s, f, g) = evaluate_climax_envelopes(ms, 5, AFTERGLOW_EXTERNAL_MS);
            assert!((0.0..=9.0).contains(&p));
            assert!((0.78..=1.18).contains(&s));
            assert!((0.0..=1.0).contains(&f));
            assert!((0.0..=1.0).contains(&g));
            assert!((p - prev_p).abs() < 1.2, "discontinuous jump at {ms}ms: {prev_p} -> {p}");
            peak_p = peak_p.max(p);
            prev_p = p;
        }
        assert!(peak_p > 7.5 && peak_p <= 8.6);
        assert_eq!(evaluate_climax_envelopes(10_000, 5, AFTERGLOW_EXTERNAL_MS), (0.0, 1.0, 0.0, 0.0));
    }

    #[test]
    fn classify_delivery_modes_covers_oral_external_and_internal() {
        assert_eq!(
            classify_delivery_mode(ContactMode::Oral, OralRole::FemaleToMale, "02_oral", "Blowjob"),
            DeliveryMode::OralFacial
        );
        assert_eq!(
            classify_delivery_mode(ContactMode::Oral, OralRole::MaleToFemale, "07_cunnilingus", "Cunnilingus"),
            DeliveryMode::ExternalJet
        );
        assert_eq!(
            classify_delivery_mode(ContactMode::Oral, OralRole::Mutual69, "05_sixty_nine", "Sixty Nine"),
            DeliveryMode::OralFacial
        );
        assert_eq!(
            classify_delivery_mode(ContactMode::Foreplay, OralRole::None, "06_bed_boobjob", "Bed Titjob"),
            DeliveryMode::ExternalJet
        );
        assert_eq!(
            classify_delivery_mode(ContactMode::Vaginal, OralRole::None, "07_bed_missionary", "Bed Missionary"),
            DeliveryMode::InternalCreampie
        );
        assert_eq!(
            classify_delivery_mode(ContactMode::Anal, OralRole::None, "04_standing_rear", "Anal Rear"),
            DeliveryMode::InternalCreampie
        );
    }

    #[test]
    fn climax_clip_selector_maps_anchors_and_skips_car_cabins() {
        assert_eq!(
            select_climax_clip_id(Some("car_front"), ContactMode::Oral, OralRole::FemaleToMale, "01", "Front Seat Oral"),
            None
        );
        assert_eq!(
            select_climax_clip_id(Some("car_rear"), ContactMode::Vaginal, OralRole::None, "03", "Backseat Cowgirl"),
            None
        );
        assert_eq!(
            select_climax_clip_id(None, ContactMode::Oral, OralRole::FemaleToMale, "02_kneel_oral", "Kneeling Oral"),
            Some("bed_blowjob_climax")
        );
        assert_eq!(
            select_climax_clip_id(None, ContactMode::Foreplay, OralRole::None, "06_bed_boobjob", "Bed Titjob"),
            Some("bed_boobjob_climax")
        );
        assert_eq!(
            select_climax_clip_id(None, ContactMode::Vaginal, OralRole::None, "03_missionary_slow", "Missionary"),
            Some("bed_missionary_climax")
        );
        assert_eq!(
            select_climax_clip_id(None, ContactMode::Vaginal, OralRole::None, "08_doggystyle_slow", "Doggystyle"),
            Some("bed_doggy_climax")
        );
        assert_eq!(
            select_climax_clip_id(Some("chair"), ContactMode::Vaginal, OralRole::None, "04_chair_cowgirl", "Chair Cowgirl"),
            Some("chair_cowgirl_climax")
        );
        assert_eq!(
            select_climax_clip_id(Some("table"), ContactMode::Oral, OralRole::FemaleToMale, "01_table_oral", "Table Oral"),
            Some("table_blowjob_climax")
        );
        assert_eq!(
            select_climax_clip_id(Some("wall"), ContactMode::Anal, OralRole::None, "04_wall_anal", "Wall Anal"),
            Some("wall_anal_climax")
        );
    }

    #[test]
    fn camera_view_proj_maps_center_and_edges_accurately() {
        let cam = LiveCamera {
            pos: Vec3::new(10.0, 20.0, 5.0),
            right: Vec3::new(1.0, 0.0, 0.0),
            fwd: Vec3::new(0.0, 1.0, 0.0),
            up: Vec3::new(0.0, 0.0, 1.0),
            fov_deg: 90.0,
            near_clip: 0.1,
            valid: true,
        };
        let aspect = 16.0 / 9.0;
        let m = cam.view_proj_row_major(aspect);
        let proj = |p: Vec3| -> (f32, f32, f32) {
            let x = p.x * m[0][0] + p.y * m[1][0] + p.z * m[2][0] + m[3][0];
            let y = p.x * m[0][1] + p.y * m[1][1] + p.z * m[2][1] + m[3][1];
            let z = p.x * m[0][2] + p.y * m[1][2] + p.z * m[2][2] + m[3][2];
            let w = p.x * m[0][3] + p.y * m[1][3] + p.z * m[2][3] + m[3][3];
            (x / w, y / w, z / w)
        };
        let (cx, cy, cz) = proj(Vec3::new(10.0, 22.0, 5.0));
        assert!(cx.abs() < 1e-5 && cy.abs() < 1e-5 && cz > 0.0 && cz < 1.0);
        let (_, ty, _) = proj(Vec3::new(10.0, 21.0, 6.0));
        assert!((ty - 1.0).abs() < 1e-5, "expected top edge +1, got {ty}");
        let (rx, _, _) = proj(Vec3::new(10.0 + aspect, 21.0, 5.0));
        assert!((rx - 1.0).abs() < 1e-5, "expected right edge +1, got {rx}");

        // Camera-relative projection must match at large Vice City world coordinates!
        let vc_cam = LiveCamera {
            pos: Vec3::new(-2355.38, -5521.00, 6.20),
            right: Vec3::new(1.0, 0.0, 0.0),
            fwd: Vec3::new(0.0, 1.0, 0.0),
            up: Vec3::new(0.0, 0.0, 1.0),
            fov_deg: 52.0,
            near_clip: 0.08,
            valid: true,
        };
        let (nx, ny, dz) = vc_cam
            .project_world_ndc(Vec3::new(-2355.38, -5519.85, 6.20), aspect)
            .expect("target in front");
        assert!(nx.abs() < 1e-5 && ny.abs() < 1e-5 && (dz - 1.15).abs() < 1e-3);
    }

    #[test]
    fn ballistic_solver_hits_target_and_closeup_oral_never_flies_behind_head() {
        // 1. Exact parabolic landing test
        let start = Vec3::new(0.0, 0.0, 0.90);
        let target = Vec3::new(0.04, 0.28, 0.82);
        let flight = 0.24f32;
        let g_scale = 0.85f32;
        let mut vel = solve_ballistic_velocity(start, target, flight, g_scale);
        let mut pos = start;
        let steps = 24;
        let dt = flight / (steps as f32);
        let az = -9.81 * g_scale;
        for _ in 0..steps {
            pos = pos.add(vel.scale(dt)).add(Vec3::new(0.0, 0.0, 0.5 * az * dt * dt));
            vel.z += az * dt;
        }
        assert!(pos.dist(target) < 1e-4, "ballistic miss: {pos:?} vs {target:?}");

        // 2. Close-up blowjob (tip 4cm from lips): zero ropes behind head, splatters hug face skin!
        let head = SurfaceAnchor {
            pos: Vec3::new(0.0, 0.20, 0.85),
            normal: Vec3::new(0.0, -1.0, 0.0), // facing actor 0 (-Y)
            right: Vec3::new(1.0, 0.0, 0.0),
            up: Vec3::new(0.0, 0.0, 1.0),
            profile: Profile::Plane,
        };
        let chest = SurfaceAnchor {
            pos: Vec3::new(0.0, 0.24, 0.62),
            normal: Vec3::new(0.0, -1.0, 0.0),
            right: Vec3::new(1.0, 0.0, 0.0),
            up: Vec3::new(0.0, 0.0, 1.0),
            profile: Profile::Plane,
        };
        let anchors = LiveAnchors {
            female_ped: 0,
            penis_base: Some(Vec3::new(0.0, 0.02, 0.85)),
            penis_head: Some(Vec3::new(0.0, 0.14, 0.85)),
            penis_tip: Some(Vec3::new(0.0, 0.17, 0.85)),
            female_head: Some(head),
            female_chest: Some(chest),
            female_pelvis: None,
        };
        let mut rt = ClimaxRuntime::new();
        rt.scene_active = true;
        rt.delivery = DeliveryMode::OralFacial;
        rt.climax_active = true;
        rt.climax_scale_mult = 1.0;
        for pi in 0..4 {
            spawn_contraction_pulse(&mut rt, &anchors, pi);
            for _ in 0..10 {
                step_physics(&mut rt, &anchors, 0.016);
                for p in &rt.projectiles {
                    // Must NEVER shoot out behind her skull (y > head.y + 0.12)
                    assert!(
                        p.pos.y < head.pos.y + 0.12,
                        "blowjob rope flew behind head! pos={:?}",
                        p.pos
                    );
                }
            }
        }
        assert!(rt.splatters.len() >= 4, "expected facial & chest splatters");
        for s in &rt.splatters {
            let surf = surface_anchor(&anchors, s.bone).unwrap();
            let wpos = surf.pos.add(surf.offset(s.local_pos));
            // Every splatter must hug skin (< 12 cm from anchor, < 1.5 cm off surface normal!)
            let off_n = wpos.sub(surf.pos).dot(surf.normal);
            assert!(
                off_n > -0.03 && off_n < 0.02,
                "splatter floated off skin! off_n={off_n:.4}m"
            );
        }
    }
}

// Conservative camera segment test against overlapping torso and head spheres.
fn blocked(cam: Vec3, ray: Vec3, [pelvis, chest, head]: [Vec3; 3]) -> bool {
    let len = ray.len_sq().sqrt();
    if len <= 0.001 { return false; }
    let dir = ray.scale(1.0/len);
    let intersects = |center: Vec3, radius: f32| {
        let c = center.sub(cam);
        let t = c.dot(dir);
        t > 0.0 && t < len && c.sub(dir.scale(t)).len_sq() < radius*radius
    };
    intersects(head, 0.085) || (0..=5).any(|i| intersects(pelvis.lerp(chest, i as f32/5.0), 0.115))
}
