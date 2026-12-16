//! Shared the Xbox title CBBE / BodySlide schema:
//! - All verified native in-game `0x833288fb` expression & `0x2deefadd` rig morph channels
//!   (extracted directly from `anim.rpf@0x106153000` & `anim.rpf@0x105b45010`).
//! - Runtime skeleton bone-sculpting parameters (male penis length/girth/glans/scrotum + optional
//!   hyper breast/butt/waist/thigh multipliers).
//! - Native `0x31266ed5` skin normal/cavity map definition tiers (Auto / Smooth / Athletic /
//!   Six-Pack Abs / Heavy).
//! - JSON preset format, built-in starter presets, and per-character auto-load assignments
//!   (`mandy`, `vicky`, `lucia`, `jason`) with atomic disk writes for live hot-reload sync.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

mod cbbe_calib_table;
pub mod cbbe_import;

/// Target characters supporting per-character auto-load presets (OBody-style).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CharacterSlot {
    Mandy,
    Vicky,
    Lucia,
    Jason,
}

impl CharacterSlot {
    pub const ALL: [CharacterSlot; 4] = [
        CharacterSlot::Mandy,
        CharacterSlot::Vicky,
        CharacterSlot::Lucia,
        CharacterSlot::Jason,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Mandy => "mandy",
            Self::Vicky => "vicky",
            Self::Lucia => "lucia",
            Self::Jason => "jason",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Mandy => "Mandy",
            Self::Vicky => "Vicky",
            Self::Lucia => "Lucia",
            Self::Jason => "Jason",
        }
    }

    pub const fn is_male(self) -> bool {
        matches!(self, Self::Jason)
    }

    pub fn from_id(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "mandy" => Some(Self::Mandy),
            "vicky" | "vicki" => Some(Self::Vicky),
            "lucia" => Some(Self::Lucia),
            "jason" => Some(Self::Jason),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BodyGender {
    Female,
    Male,
    Universal,
}

impl BodyGender {
    /// Strict gender check against a target character slot.
    pub const fn matches_slot(self, slot: CharacterSlot) -> bool {
        match self {
            Self::Female => !slot.is_male(),
            Self::Male => slot.is_male(),
            Self::Universal => true,
        }
    }
}

/// native in-game `0x31266ed5` body normal/cavity map definition tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormalTier {
    /// Automatically chooses Smooth / Athletic / Six-Pack Abs / Ripped / Bodybuilder / Heavy from sliders.
    #[default]
    Auto,
    /// Vanilla smooth skin normals (`0x0edc2fe7`).
    Smooth,
    /// Toned / athletic definition (`0xad22b2c5`).
    Athletic,
    /// Shredded six-pack abs & deep muscle cuts (`0xb81fa1e0`, Lucia Tier 3 / Jason Max).
    SixPackAbs,
    /// Lucia-exclusive Tier 4 Ripped / Shredded Max (`0x0b4d677a`, kit `0x4eec8703`).
    Ripped,
    /// Lucia-exclusive Tier 5 Bodybuilder / Steroid (*Making Gainz*, `0x88b37d85`, kit `0x60b2aa8f`).
    Bodybuilder,
    /// Soft / heavy curvy body folds (`0x452795e0`).
    Heavy,
}

impl NormalTier {
    pub const ALL: [NormalTier; 7] = [
        NormalTier::Auto,
        NormalTier::Smooth,
        NormalTier::Athletic,
        NormalTier::SixPackAbs,
        NormalTier::Ripped,
        NormalTier::Bodybuilder,
        NormalTier::Heavy,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (From Sliders)",
            Self::Smooth => "Smooth / Vanilla",
            Self::Athletic => "Athletic / Toned",
            Self::SixPackAbs => "Shredded Six-Pack Abs",
            Self::Ripped => "Ripped / Shredded (Lv4)",
            Self::Bodybuilder => "Bodybuilder / Steroid (Lv5)",
            Self::Heavy => "Soft / Heavy Curves",
        }
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::Auto)
    }

    pub fn to_index(self) -> usize {
        Self::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }
}

/// native in-game `skin_overlays.json` stretchmark placement style (`mode=6`, pure normal maps).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StretchmarksStyle {
    #[default]
    Off,
    /// Outer thighs & hips (`0x4AEC_C0C7`).
    HipsThighs,
    /// Hips, outer thighs & upper glutes (`0x4AEC_C0C7` + `0x891E_BD2A`).
    HipsButt,
    /// Full body: hips/thighs/butt + upper belly/torso (`+ 0xAD9C_3CA0`).
    FullBody,
}

impl StretchmarksStyle {
    pub const ALL: [Self; 4] = [Self::Off, Self::HipsThighs, Self::HipsButt, Self::FullBody];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::HipsThighs => "Hips & Thighs",
            Self::HipsButt => "Hips & Butt",
            Self::FullBody => "Full Body (Belly+Hips)",
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::HipsThighs => 1,
            Self::HipsButt => 2,
            Self::FullBody => 3,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::HipsThighs,
            2 => Self::HipsButt,
            3 => Self::FullBody,
            _ => Self::Off,
        }
    }
}

/// native in-game `skin_overlays.json` `mode=4` chromophore tanline & sunburn presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TanlinesStyle {
    #[default]
    Off,
    /// Triangle bikini top (`0x0C03_6957`) + bikini bottom (`0x033A_DABF`).
    Bikini,
    /// Halter bikini top (`0xE78D_A06C`) + bikini bottom (`0x033A_DABF`).
    HalterBikini,
    /// Tank top (`0x9FF7_9141`) + shorts (`0xB450_62AE`).
    TankShorts,
    /// Crop top (`0x232E_8B0E`) + bikini bottom (`0x033A_DABF`).
    CropBikini,
    /// Sunburn triangle bikini (`0x067A_92B8` + `0x0858_D3DA`, hemoglobin flush).
    SunburnBikini,
}

impl TanlinesStyle {
    pub const ALL: [Self; 6] = [
        Self::Off,
        Self::Bikini,
        Self::HalterBikini,
        Self::TankShorts,
        Self::CropBikini,
        Self::SunburnBikini,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Bikini => "Bikini",
            Self::HalterBikini => "Halter Bikini",
            Self::TankShorts => "Tank & Shorts",
            Self::CropBikini => "Crop & Bikini",
            Self::SunburnBikini => "Sunburn Bikini",
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Bikini => 1,
            Self::HalterBikini => 2,
            Self::TankShorts => 3,
            Self::CropBikini => 4,
            Self::SunburnBikini => 5,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Bikini,
            2 => Self::HalterBikini,
            3 => Self::TankShorts,
            4 => Self::CropBikini,
            5 => Self::SunburnBikini,
            _ => Self::Off,
        }
    }
}

/// native in-game 3D strand pubic hair styles (`0x8C8F_5410` / `0xA228_CC57`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PubicHairStyle {
    #[default]
    Default,
    Shaved,
    Light,
    Natural,
    FullBush,
}

impl PubicHairStyle {
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Shaved,
        Self::Light,
        Self::Natural,
        Self::FullBush,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Default (Stock)",
            Self::Shaved => "Shaved / Bare",
            Self::Light => "Light Trimmed",
            Self::Natural => "Natural Bush",
            Self::FullBush => "Full Thick Bush",
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Default => 0,
            Self::Shaved => 1,
            Self::Light => 2,
            Self::Natural => 3,
            Self::FullBush => 4,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Shaved,
            2 => Self::Light,
            3 => Self::Natural,
            4 => Self::FullBush,
            _ => Self::Default,
        }
    }
}

/// native in-game 3D strand armpit hair styles (`0x13CF_4B00` + `Shave_Bodyhair_001..003`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArmpitHairStyle {
    #[default]
    Default,
    Shaved,
    Stubble,
    Light,
    Regular,
    Thick,
}

impl ArmpitHairStyle {
    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::Shaved,
        Self::Stubble,
        Self::Light,
        Self::Regular,
        Self::Thick,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Default (Stock)",
            Self::Shaved => "Shaved / Smooth",
            Self::Stubble => "Light Stubble",
            Self::Light => "Light Hair",
            Self::Regular => "Natural Hairy",
            Self::Thick => "Full Thick Hair",
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Default => 0,
            Self::Shaved => 1,
            Self::Stubble => 2,
            Self::Light => 3,
            Self::Regular => 4,
            Self::Thick => 5,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Shaved,
            2 => Self::Stubble,
            3 => Self::Light,
            4 => Self::Regular,
            5 => Self::Thick,
            _ => Self::Default,
        }
    }
}

/// Verified native in-game `hair_tables.json` `colour_sets` choices for body/pubic/armpit hair.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HairColorChoice {
    #[default]
    MatchHead,
    JetBlack,
    NaturalBlack,
    DarkBrown,
    Chestnut,
    AshBrown,
    Copper,
    Auburn,
    Burgundy,
    Ginger,
    DarkBlonde,
    GoldenBlonde,
    BleachBlonde,
    Platinum,
    Silver,
    White,
    Pink,
    RosePink,
    NeonRed,
    Blue,
    Purple,
    NeonGreen,
}

impl HairColorChoice {
    pub const ALL: [Self; 22] = [
        Self::MatchHead,
        Self::JetBlack,
        Self::NaturalBlack,
        Self::DarkBrown,
        Self::Chestnut,
        Self::AshBrown,
        Self::Copper,
        Self::Auburn,
        Self::Burgundy,
        Self::Ginger,
        Self::DarkBlonde,
        Self::GoldenBlonde,
        Self::BleachBlonde,
        Self::Platinum,
        Self::Silver,
        Self::White,
        Self::Pink,
        Self::RosePink,
        Self::NeonRed,
        Self::Blue,
        Self::Purple,
        Self::NeonGreen,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::MatchHead => "Match Head Hair",
            Self::JetBlack => "Jet Black",
            Self::NaturalBlack => "Natural Black",
            Self::DarkBrown => "Dark Brown",
            Self::Chestnut => "Chestnut Brown",
            Self::AshBrown => "Ash Brown",
            Self::Copper => "Copper Brown",
            Self::Auburn => "Auburn Red",
            Self::Burgundy => "Burgundy Red",
            Self::Ginger => "Ginger / Orange",
            Self::DarkBlonde => "Dark Blonde",
            Self::GoldenBlonde => "Golden Blonde",
            Self::BleachBlonde => "Bleach Blonde",
            Self::Platinum => "Platinum",
            Self::Silver => "Silver / Gray",
            Self::White => "White",
            Self::Pink => "Hot Pink",
            Self::RosePink => "Rose Pink",
            Self::NeonRed => "Neon Red",
            Self::Blue => "Electric Blue",
            Self::Purple => "Purple",
            Self::NeonGreen => "Neon Green",
        }
    }

    pub const fn color_set_hash(self) -> u32 {
        match self {
            Self::MatchHead => 0,
            Self::JetBlack => 0x2F94_D443,
            Self::NaturalBlack => 0x3F54_FB32,
            Self::DarkBrown => 0xCBD4_7BDB,
            Self::Chestnut => 0xD08C_7B6F,
            Self::AshBrown => 0xF74E_CC63,
            Self::Copper => 0xC91D_C6D8,
            Self::Auburn => 0x9827_5927,
            Self::Burgundy => 0xB0F3_EB99,
            Self::Ginger => 0xD202_974C,
            Self::DarkBlonde => 0x4C5C_EDD0,
            Self::GoldenBlonde => 0x882D_570B,
            Self::BleachBlonde => 0xFDFF_39D6,
            Self::Platinum => 0x2CEA_4222,
            Self::Silver => 0xA5DF_4FB1,
            Self::White => 0xC3D8_F03F,
            Self::Pink => 0x700E_0A1D,
            Self::RosePink => 0xC765_F108,
            Self::NeonRed => 0x080F_4654,
            Self::Blue => 0xF64E_B9E9,
            Self::Purple => 0x82EF_241D,
            Self::NeonGreen => 0xFC6D_6A23,
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::MatchHead => 0,
            Self::JetBlack => 1,
            Self::NaturalBlack => 2,
            Self::DarkBrown => 3,
            Self::Chestnut => 4,
            Self::AshBrown => 5,
            Self::Copper => 6,
            Self::Auburn => 7,
            Self::Burgundy => 8,
            Self::Ginger => 9,
            Self::DarkBlonde => 10,
            Self::GoldenBlonde => 11,
            Self::BleachBlonde => 12,
            Self::Platinum => 13,
            Self::Silver => 14,
            Self::White => 15,
            Self::Pink => 16,
            Self::RosePink => 17,
            Self::NeonRed => 18,
            Self::Blue => 19,
            Self::Purple => 20,
            Self::NeonGreen => 21,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::JetBlack,
            2 => Self::NaturalBlack,
            3 => Self::DarkBrown,
            4 => Self::Chestnut,
            5 => Self::AshBrown,
            6 => Self::Copper,
            7 => Self::Auburn,
            8 => Self::Burgundy,
            9 => Self::Ginger,
            10 => Self::DarkBlonde,
            11 => Self::GoldenBlonde,
            12 => Self::BleachBlonde,
            13 => Self::Platinum,
            14 => Self::Silver,
            15 => Self::White,
            16 => Self::Pink,
            17 => Self::RosePink,
            18 => Self::NeonRed,
            19 => Self::Blue,
            20 => Self::Purple,
            21 => Self::NeonGreen,
            _ => Self::MatchHead,
        }
    }
}

/// native in-game skin overlays (cellulite, stretchmarks, tanlines, body oil), native ped sweat,
/// & 3D body hair settings.
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BodyDetails {
    pub cellulite: f32,
    pub stretchmarks_style: StretchmarksStyle,
    pub stretchmarks: f32,
    pub tanlines_style: TanlinesStyle,
    pub tanlines: f32,
    pub pubic_hair_style: PubicHairStyle,
    pub pubic_hair_color: HairColorChoice,
    pub armpit_hair_style: ArmpitHairStyle,
    pub armpit_hair_color: HairColorChoice,
    /// native in-game Skin Overlay Mode 7 glossy body oil film (`0.0..=1.0`, skin only).
    pub body_oil: f32,
    /// native in-game ped sweat & Mode 9 anatomical sweat sheen (`0.0..=1.0`).
    pub body_sweat: f32,
}

impl BodyDetails {
    #[inline]
    pub fn is_default(&self) -> bool {
        self.cellulite < 0.005
            && (matches!(self.stretchmarks_style, StretchmarksStyle::Off) || self.stretchmarks < 0.005)
            && (matches!(self.tanlines_style, TanlinesStyle::Off) || self.tanlines < 0.005)
            && matches!(self.pubic_hair_style, PubicHairStyle::Default)
            && matches!(self.pubic_hair_color, HairColorChoice::MatchHead)
            && matches!(self.armpit_hair_style, ArmpitHairStyle::Default)
            && matches!(self.armpit_hair_color, HairColorChoice::MatchHead)
            && self.body_oil < 0.005
            && self.body_sweat < 0.005
    }

    pub fn pack_u64(&self) -> u64 {
        let cell = (self.cellulite.clamp(0.0, 1.0) * 100.0).round() as u64;
        let sm_style = self.stretchmarks_style.to_u8() as u64;
        let sm_pct = (self.stretchmarks.clamp(0.0, 1.0) * 100.0).round() as u64;
        let tan_style = self.tanlines_style.to_u8() as u64;
        let tan_pct = (self.tanlines.clamp(0.0, 1.0) * 100.0).round() as u64;
        let pub_style = self.pubic_hair_style.to_u8() as u64;
        let pub_col = self.pubic_hair_color.to_u8() as u64;
        let arm_style = self.armpit_hair_style.to_u8() as u64;
        let arm_col = self.armpit_hair_color.to_u8() as u64;
        let oil_pct = (self.body_oil.clamp(0.0, 1.0) * 100.0).round() as u64;
        let sweat_pct = (self.body_sweat.clamp(0.0, 1.0) * 100.0).round() as u64;
        (cell & 0x7F)
            | ((sm_style & 0x7) << 7)
            | ((sm_pct & 0x7F) << 10)
            | ((tan_style & 0x7) << 17)
            | ((tan_pct & 0x7F) << 20)
            | ((pub_style & 0x7) << 27)
            | ((pub_col & 0x1F) << 30)
            | ((arm_style & 0x7) << 35)
            | ((arm_col & 0x1F) << 38)
            | ((oil_pct & 0x7F) << 43)
            | ((sweat_pct & 0x7F) << 50)
    }

    pub fn unpack_u64(bits: u64) -> Self {
        let cell = (bits & 0x7F).min(100) as f32 / 100.0;
        let sm_style = StretchmarksStyle::from_u8(((bits >> 7) & 0x7) as u8);
        let sm_pct = ((bits >> 10) & 0x7F).min(100) as f32 / 100.0;
        let tan_style = TanlinesStyle::from_u8(((bits >> 17) & 0x7) as u8);
        let tan_pct = ((bits >> 20) & 0x7F).min(100) as f32 / 100.0;
        let pub_style = PubicHairStyle::from_u8(((bits >> 27) & 0x7) as u8);
        let pub_col = HairColorChoice::from_u8(((bits >> 30) & 0x1F) as u8);
        let arm_style = ArmpitHairStyle::from_u8(((bits >> 35) & 0x7) as u8);
        let arm_col = HairColorChoice::from_u8(((bits >> 38) & 0x1F) as u8);
        let oil_pct = ((bits >> 43) & 0x7F).min(100) as f32 / 100.0;
        let sweat_pct = ((bits >> 50) & 0x7F).min(100) as f32 / 100.0;
        Self {
            cellulite: cell,
            stretchmarks_style: sm_style,
            stretchmarks: sm_pct,
            tanlines_style: tan_style,
            tanlines: tan_pct,
            pubic_hair_style: pub_style,
            pubic_hair_color: pub_col,
            armpit_hair_style: arm_style,
            armpit_hair_color: arm_col,
            body_oil: oil_pct,
            body_sweat: sweat_pct,
        }
    }

    /// Signature of GPU skin overlays requiring a ped composer rebuild (Cellulite, Stretchmarks,
    /// Tanlines, and Mode 7 Body Oil). `body_sweat` is intentionally excluded because it updates
    /// live every frame via `UpdatePedShaderInstance` with zero appearance reload.
    #[inline]
    pub fn skin_overlay_sig(&self) -> u64 {
        let bits = self.pack_u64();
        (bits & 0x07FF_FFFF) | (((bits >> 43) & 0x7F) << 27)
    }

    #[inline]
    pub fn body_hair_sig(&self) -> u32 {
        ((self.pack_u64() >> 27) & 0xFFFF) as u32
    }
}

/// Slider UI category (shared between In-Game Body Studio & Offline VI-BodySlide-Studio).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SliderCategory {
    BreastsChest,
    ButtHips,
    WaistAbs,
    LegsArms,
    TorsoProportions,
    MaleAnatomy,
    HyperBones,
}

impl SliderCategory {
    pub const ALL: [SliderCategory; 7] = [
        SliderCategory::BreastsChest,
        SliderCategory::ButtHips,
        SliderCategory::WaistAbs,
        SliderCategory::LegsArms,
        SliderCategory::TorsoProportions,
        SliderCategory::MaleAnatomy,
        SliderCategory::HyperBones,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::BreastsChest => "Breasts & Chest",
            Self::ButtHips => "Butt & Hips",
            Self::WaistAbs => "Waist, Belly & Abs",
            Self::LegsArms => "Legs & Arms",
            Self::TorsoProportions => "Torso & Proportions",
            Self::MaleAnatomy => "Male Anatomy (Jason)",
            Self::HyperBones => "Hyper Bone Sculpt (Extra)",
        }
    }
}

/// native in-game `0x833288fb` expression -> `0x2deefadd` rig channel descriptor.
#[derive(Clone, Copy, Debug)]
pub struct NativeMorphChannel {
    pub id: &'static str,
    pub label: &'static str,
    pub category: SliderCategory,
    pub female: bool,
    pub male: bool,
    pub expr_hash: u32,
    pub pos_rig_hash: u32,
    pub neg_rig_hash: Option<u32>,
    /// Safe standard range (`min..=max`), e.g. `-1.0..=1.0` or `0.0..=1.0`.
    pub std_min: f32,
    pub std_max: f32,
    /// Uncapped / extended BodySlide range (`ext_min..=ext_max`), e.g. `-1.5..=2.2`.
    pub ext_min: f32,
    pub ext_max: f32,
}

/// All 36 verified native in-game `Body_Shapes` expression/rig channels (extracted from `anim.rpf@0x106153000`
/// and verified against `LOD0_Body_Shapes_Female` & `LOD0_Body_Shapes_Male` at `anim.rpf@0x105b45010`).
pub const NATIVE_MORPH_CHANNELS: &[NativeMorphChannel] = &[
    // --- Breasts & Chest ---
    NativeMorphChannel {
        id: "gcbreasts",
        label: "Breast Size",
        category: SliderCategory::BreastsChest,
        female: true,
        male: false,
        expr_hash: 0x70B0_D600,
        pos_rig_hash: 0x377B_0101,
        neg_rig_hash: Some(0x48F9_0678),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 2.2,
    },
    NativeMorphChannel {
        id: "gcbreastheight",
        label: "Breast Height (Perk / Sag)",
        category: SliderCategory::BreastsChest,
        female: true,
        male: false,
        expr_hash: 0xB51B_08C2,
        pos_rig_hash: 0xF9BC_636E,
        neg_rig_hash: Some(0x12B6_DD5F),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.5,
        ext_max: 1.5,
    },
    NativeMorphChannel {
        id: "gcbreastspacing",
        label: "Breast Spacing (Close / Wide)",
        category: SliderCategory::BreastsChest,
        female: true,
        male: false,
        expr_hash: 0x2651_EB30,
        pos_rig_hash: 0xB3E7_142F,
        neg_rig_hash: Some(0x36C8_00C8),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.5,
        ext_max: 1.5,
    },
    NativeMorphChannel {
        id: "gccleavage",
        label: "Cleavage / Push-Up",
        category: SliderCategory::BreastsChest,
        female: true,
        male: false,
        expr_hash: 0x046F_C973,
        pos_rig_hash: 0xF9DC_7B4C,
        neg_rig_hash: Some(0xC771_7EDF),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcplasticbreasts",
        label: "Breast Roundness / Implants",
        category: SliderCategory::BreastsChest,
        female: true,
        male: false,
        expr_hash: 0xB0EA_E798,
        pos_rig_hash: 0x8A7D_0C78,
        neg_rig_hash: Some(0xB2EF_CB7F),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcchestheight",
        label: "Chest Height",
        category: SliderCategory::BreastsChest,
        female: true,
        male: true,
        expr_hash: 0xBD1A_803C,
        pos_rig_hash: 0xA064_C82B,
        neg_rig_hash: Some(0x9B89_A2B0),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.4,
        ext_max: 1.4,
    },
    NativeMorphChannel {
        id: "gcweightchest",
        label: "Chest Fullness / Volume",
        category: SliderCategory::BreastsChest,
        female: true,
        male: true,
        expr_hash: 0x4C36_E931,
        pos_rig_hash: 0xFBC1_8785,
        neg_rig_hash: Some(0x4716_4EB7),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 2.0,
    },
    NativeMorphChannel {
        id: "gcmusclechest",
        label: "Chest / Pecs Muscle",
        category: SliderCategory::BreastsChest,
        female: true,
        male: true,
        expr_hash: 0xACC9_E540,
        pos_rig_hash: 0xF8CA_1901,
        neg_rig_hash: Some(0xDBA5_F186),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    // --- Butt & Hips ---
    NativeMorphChannel {
        id: "gcbutt",
        label: "Butt Shape / Projection",
        category: SliderCategory::ButtHips,
        female: true,
        male: true,
        expr_hash: 0x6771_D74B,
        pos_rig_hash: 0x5A50_2AE2,
        neg_rig_hash: Some(0xCCD0_4271),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 2.2,
    },
    NativeMorphChannel {
        id: "gcweightbutt",
        label: "Butt Size / Fullness",
        category: SliderCategory::ButtHips,
        female: true,
        male: true,
        expr_hash: 0x7D60_5FDC,
        pos_rig_hash: 0xB65F_7951,
        neg_rig_hash: Some(0x1D70_BFC2),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 2.2,
    },
    NativeMorphChannel {
        id: "gcmusclebutt",
        label: "Glute Muscle / Lift",
        category: SliderCategory::ButtHips,
        female: true,
        male: true,
        expr_hash: 0x1342_F586,
        pos_rig_hash: 0x2267_FEEB,
        neg_rig_hash: Some(0xC9A0_21C1),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gchipwidth",
        label: "Hip Width",
        category: SliderCategory::ButtHips,
        female: true,
        male: true,
        expr_hash: 0x7081_0061,
        pos_rig_hash: 0x6C83_D62B,
        neg_rig_hash: Some(0x5FEE_9DBE),
        std_min: -0.5,
        std_max: 1.0,
        ext_min: -1.0,
        ext_max: 2.0,
    },
    NativeMorphChannel {
        id: "gchipheight",
        label: "Hip Height",
        category: SliderCategory::ButtHips,
        female: true,
        male: true,
        expr_hash: 0x6D8A_C802,
        pos_rig_hash: 0xA64A_2B22,
        neg_rig_hash: Some(0xEE16_A69C),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.4,
        ext_max: 1.4,
    },
    NativeMorphChannel {
        id: "gcweighthip",
        label: "Hip Curves / Volume",
        category: SliderCategory::ButtHips,
        female: true,
        male: true,
        expr_hash: 0x15D0_A4A8,
        pos_rig_hash: 0x0978_BF99,
        neg_rig_hash: Some(0x596B_89F1),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 2.2,
    },
    NativeMorphChannel {
        id: "gcmusclehip",
        label: "Hip Muscle",
        category: SliderCategory::ButtHips,
        female: true,
        male: true,
        expr_hash: 0x2BAE_83F2,
        pos_rig_hash: 0xFC1A_AED3,
        neg_rig_hash: Some(0xD480_A9EE),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.6,
    },
    // --- Waist, Belly & Abs ---
    NativeMorphChannel {
        id: "gcweightmuffin",
        label: "Waist Width (Neg=Snatched)",
        category: SliderCategory::WaistAbs,
        female: true,
        male: true,
        expr_hash: 0xDE96_EAB6,
        pos_rig_hash: 0xB0C8_1E7F,
        neg_rig_hash: Some(0x9FFE_C641),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.6,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcweightbelly",
        label: "Belly (Neg=Flat, Pos=Full)",
        category: SliderCategory::WaistAbs,
        female: true,
        male: true,
        expr_hash: 0x3CE4_43F0,
        pos_rig_hash: 0xEFC8_58C0,
        neg_rig_hash: Some(0x74A5_940E),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.4,
        ext_max: 2.0,
    },
    NativeMorphChannel {
        id: "gcmusclebelly",
        label: "Abs / Core Sculpt",
        category: SliderCategory::WaistAbs,
        female: true,
        male: true,
        expr_hash: 0x9E38_A73E,
        pos_rig_hash: 0x860A_629A,
        neg_rig_hash: Some(0x561A_14CC),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcmusclemuffin",
        label: "Obliques / Side Abs",
        category: SliderCategory::WaistAbs,
        female: true,
        male: true,
        expr_hash: 0x020F_BAE0,
        pos_rig_hash: 0x3F08_8CD7,
        neg_rig_hash: Some(0x0CCC_E700),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    // --- Legs & Arms ---
    NativeMorphChannel {
        id: "gcweightthigh",
        label: "Thigh Thickness / Curves",
        category: SliderCategory::LegsArms,
        female: true,
        male: true,
        expr_hash: 0x8AB1_6CDE,
        pos_rig_hash: 0x525A_6395,
        neg_rig_hash: Some(0x7636_CA63),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 2.0,
    },
    NativeMorphChannel {
        id: "gcmusclethigh",
        label: "Thigh / Quad Muscle",
        category: SliderCategory::LegsArms,
        female: true,
        male: true,
        expr_hash: 0x5E04_6BF7,
        pos_rig_hash: 0x9E37_DC2E,
        neg_rig_hash: Some(0xEE5E_FE7C),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcweightcalf",
        label: "Calf Volume",
        category: SliderCategory::LegsArms,
        female: true,
        male: true,
        expr_hash: 0x04C1_466F,
        pos_rig_hash: 0x4C92_B04A,
        neg_rig_hash: Some(0xB392_5C52),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 2.2,
    },
    NativeMorphChannel {
        id: "gcmusclecalf",
        label: "Calf Muscle",
        category: SliderCategory::LegsArms,
        female: true,
        male: true,
        expr_hash: 0x38E8_3680,
        pos_rig_hash: 0x798A_A11F,
        neg_rig_hash: Some(0xE678_1BB4),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 2.5,
    },
    NativeMorphChannel {
        id: "gcweightupperarm",
        label: "Upper Arm Fullness",
        category: SliderCategory::LegsArms,
        female: true,
        male: true,
        expr_hash: 0x488A_AFC9,
        pos_rig_hash: 0xC8A4_1369,
        neg_rig_hash: Some(0x5A70_29E5),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcmuscleupperarm",
        label: "Upper Arm Muscle",
        category: SliderCategory::LegsArms,
        female: true,
        male: true,
        expr_hash: 0x7F76_781D,
        pos_rig_hash: 0x3765_7A6B,
        neg_rig_hash: Some(0x7C25_E2B8),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcmusclebiceps",
        label: "Biceps Peak",
        category: SliderCategory::LegsArms,
        female: true,
        male: true,
        expr_hash: 0xC88F_0058,
        pos_rig_hash: 0xC0FD_5915,
        neg_rig_hash: Some(0x6DB5_E9A1),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcmuscletriceps",
        label: "Triceps Definition",
        category: SliderCategory::LegsArms,
        female: true,
        male: true,
        expr_hash: 0x0C63_8D39,
        pos_rig_hash: 0xA981_E727,
        neg_rig_hash: Some(0x0D3E_1127),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcweightforearm",
        label: "Forearm Fullness",
        category: SliderCategory::LegsArms,
        female: true,
        male: true,
        expr_hash: 0xD58E_F471,
        pos_rig_hash: 0x7E5F_130B,
        neg_rig_hash: Some(0x49C5_AC98),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcmuscleforearm",
        label: "Forearm Muscle",
        category: SliderCategory::LegsArms,
        female: true,
        male: true,
        expr_hash: 0x10E5_DBA7,
        pos_rig_hash: 0x33C4_E1EA,
        neg_rig_hash: Some(0xA4B7_8DE6),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    // --- Torso & Proportions ---
    NativeMorphChannel {
        id: "gcweightshoulder",
        label: "Shoulder Width / Mass",
        category: SliderCategory::TorsoProportions,
        female: true,
        male: true,
        expr_hash: 0x4FA3_7EEA,
        pos_rig_hash: 0x6D82_64CA,
        neg_rig_hash: Some(0xFB03_9566),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcmuscleshoulder",
        label: "Shoulder / Deltoid Muscle",
        category: SliderCategory::TorsoProportions,
        female: true,
        male: true,
        expr_hash: 0xF499_2B1F,
        pos_rig_hash: 0xAB82_DA7B,
        neg_rig_hash: Some(0xD986_861D),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcweightback",
        label: "Back Fullness",
        category: SliderCategory::TorsoProportions,
        female: true,
        male: true,
        expr_hash: 0x8D9F_6ACF,
        pos_rig_hash: 0x722B_3991,
        neg_rig_hash: Some(0xE794_22CF),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcmuscleback",
        label: "Back / Lats Muscle",
        category: SliderCategory::TorsoProportions,
        female: true,
        male: true,
        expr_hash: 0x9CE1_3CA4,
        pos_rig_hash: 0x083E_8443,
        neg_rig_hash: Some(0x54E5_2E85),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcweightneck",
        label: "Neck Thickness",
        category: SliderCategory::TorsoProportions,
        female: true,
        male: true,
        expr_hash: 0x9CED_FC34,
        pos_rig_hash: 0x3346_33C1,
        neg_rig_hash: Some(0xEFC4_DBFF),
        std_min: -1.0,
        std_max: 1.0,
        ext_min: -1.2,
        ext_max: 1.6,
    },
    NativeMorphChannel {
        id: "gcmuscleneck",
        label: "Neck / Traps Muscle",
        category: SliderCategory::TorsoProportions,
        female: true,
        male: true,
        expr_hash: 0xAF12_3D68,
        pos_rig_hash: 0x97D1_11CF,
        neg_rig_hash: Some(0x260C_5EFD),
        std_min: 0.0,
        std_max: 1.0,
        ext_min: 0.0,
        ext_max: 1.8,
    },
    NativeMorphChannel {
        id: "gcheadscale",
        label: "Head Scale",
        category: SliderCategory::TorsoProportions,
        female: true,
        male: false,
        expr_hash: 0xE7B0_939B,
        pos_rig_hash: 0x9C97_8205,
        neg_rig_hash: None,
        std_min: -0.5,
        std_max: 0.5,
        ext_min: -0.8,
        ext_max: 0.8,
    },
];

/// Bone-level sculpting multipliers (multiplicative on top of the Xbox title & VISF poses!).
/// `1.0` = neutral / stock (no bone-scale override).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoneSculpt {
    /// Jason penis shaft length scale (`MH_C_PenisBase` local X). `1.0` = stock (~15.7 cm erect in VISF), `1.5` = ~23.5 cm.
    pub penis_length: f32,
    /// Jason penis shaft girth scale (`MH_C_PenisBase` local Y & Z).
    pub penis_girth: f32,
    /// Jason glans/head scale (`MH_C_PenisHead` uniform XYZ).
    pub penis_head: f32,
    /// Jason scrotum / testicles scale (`MH_C_Scrotum`, `MH_L/R_Testicle`).
    pub scrotum_size: f32,
    /// Optional extra breast bone scale (`BM_L/R_Breast`, `1.0` = rely purely on native `gcbreasts` morph).
    pub breast_bone_scale: f32,
    /// Optional extra butt bone scale (`BM_L/R_Butt`, `MH_L/R_Butt`, `1.0` = rely purely on native `gcbutt`/`gcweightbutt`).
    pub butt_bone_scale: f32,
    /// Optional extra waist pinch (`BM_Stomach` / `BM_L/R_Spine1`, `1.0` = neutral, `<1.0` = narrower waist).
    pub waist_bone_scale: f32,
    /// Optional extra thigh bone fullness (`BM_L/R_Thigh`, `1.0` = neutral).
    pub thigh_bone_scale: f32,
    /// Optional extra calf bone fullness (`BM_L/R_Calf` radial Y/Z, `1.0` = neutral).
    pub calf_bone_scale: f32,
}

impl Default for BoneSculpt {
    fn default() -> Self {
        Self {
            penis_length: 1.0,
            penis_girth: 1.0,
            penis_head: 1.0,
            scrotum_size: 1.0,
            breast_bone_scale: 1.0,
            butt_bone_scale: 1.0,
            waist_bone_scale: 1.0,
            thigh_bone_scale: 1.0,
            calf_bone_scale: 1.0,
        }
    }
}

impl BoneSculpt {
    pub fn is_neutral(&self) -> bool {
        (self.penis_length - 1.0).abs() < 0.005
            && (self.penis_girth - 1.0).abs() < 0.005
            && (self.penis_head - 1.0).abs() < 0.005
            && (self.scrotum_size - 1.0).abs() < 0.005
            && (self.breast_bone_scale - 1.0).abs() < 0.005
            && (self.butt_bone_scale - 1.0).abs() < 0.005
            && (self.waist_bone_scale - 1.0).abs() < 0.005
            && (self.thigh_bone_scale - 1.0).abs() < 0.005
            && (self.calf_bone_scale - 1.0).abs() < 0.005
    }
}

/// Complete BodySlide-style body preset stored as `mods/body_studio/presets/<slug>.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BodyPreset {
    pub schema_version: u32,
    pub name: String,
    pub author: String,
    pub gender: BodyGender,
    pub description: String,
    /// Allow extended slider ranges beyond `[-1.0, +1.0]`.
    pub uncapped: bool,
    /// Native normal/cavity map tier (Auto / Smooth / Athletic / Six-Pack Abs / Heavy).
    pub normal_tier: NormalTier,
    /// Skin surface wetness / oil gloss sheen (`0.0` = matte natural skin, `1.0` = wet/oily sheen).
    pub skin_wetness: f32,
    /// Sculpted skin normal-map definition strength (`0.0` = smooth, `1.0` = native full, `1.5` = crisp).
    pub normal_strength: f32,
    /// Optional baked custom CBBE skin normal-map pack slug under `mods/body_studio/skins/<slug>/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_skin_normal: Option<String>,
    /// Original Skyrim CBBE / 3BA / OBody slider values (0..100+ normalized to 0..1+) preserved
    /// verbatim for exact 1:1 per-vertex `.osd` morphing in VI BodySlide Studio & Blender export.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cbbe_sliders: BTreeMap<String, f32>,
    /// Native `GC*` expression/rig channel values (`channel_id -> float`).
    pub morphs: BTreeMap<String, f32>,
    /// Runtime skeleton bone-scale multipliers (male genitals + optional hyper sculpting).
    pub bones: BoneSculpt,
    /// Native skin overlays (cellulite, stretchmarks, tanlines) & 3D pubic/armpit hair settings.
    #[serde(default)]
    pub details: BodyDetails,
}

impl Default for BodyPreset {
    fn default() -> Self {
        Self::stock("Vanilla Stock", BodyGender::Universal)
    }
}

impl BodyPreset {
    pub fn stock(name: impl Into<String>, gender: BodyGender) -> Self {
        Self {
            schema_version: 1,
            name: name.into(),
            author: "VI Body Studio".into(),
            gender,
            description: "Neutral baseline — preserves character stock shape.".into(),
            uncapped: false,
            normal_tier: NormalTier::Auto,
            skin_wetness: 0.0,
            normal_strength: 1.0,
            custom_skin_normal: None,
            cbbe_sliders: BTreeMap::new(),
            morphs: BTreeMap::new(),
            bones: BoneSculpt::default(),
            details: BodyDetails::default(),
        }
    }

    /// Exact literal the Xbox title Look 0 `0DRP` body-shape preset for each playable character
    /// (extracted directly from `packs.rpf` `0DRP` `tag[0x6b3fb5a6]` / `0x36313cc7` -> `real_expr_psin.json`).
    pub fn vanilla_character(slot: CharacterSlot) -> Self {
        let gender = if slot.is_male() { BodyGender::Male } else { BodyGender::Female };
        let mut p = Self::stock(format!("{} Stock (Look 0)", slot.display_name()), gender);
        p.author = "Rockstar the Xbox title Look 0".into();
        match slot {
            CharacterSlot::Mandy => {
                // Mandy Look 0 (0xde172cc1) exact 0DRP body-shape channels
                p.description = "Literal the Xbox title Mandy Look 0 (0xde172cc1) native body-shape preset.".into();
                p.set_morph("gchipwidth", 0.60);
                p.set_morph("gcbreasts", 0.40);
                p.set_morph("gcmusclebutt", 0.40);
                p.set_morph("gcweightbutt", 0.20);
                p.set_morph("gcchestheight", -0.60);
                p.set_morph("gcbreastheight", -0.40);
                p.set_morph("gcweightcalf", 0.20);
                p.set_morph("gcweighthip", 0.20);
                p.set_morph("gcweightthigh", 0.40);
                // 0x1d61da02 muscle group (+0.20 across body muscle channels; thigh & calf reset to 0.0)
                for id in [
                    "gcmusclechest",
                    "gcmusclehip",
                    "gcmusclebelly",
                    "gcmusclemuffin",
                    "gcmuscleupperarm",
                    "gcmusclebiceps",
                    "gcmuscletriceps",
                    "gcmuscleforearm",
                    "gcmuscleshoulder",
                    "gcmuscleback",
                    "gcmuscleneck",
                ] {
                    p.set_morph(id, 0.20);
                }
            }
            CharacterSlot::Vicky => {
                // Vicky Look 0 (0x4858a4fc) exact 0DRP body-shape channels
                p.description = "Literal the Xbox title Vicky Look 0 (0x4858a4fc) native body-shape preset.".into();
                p.set_morph("gcbreasts", 0.70);
                p.set_morph("gcweightbutt", 0.40);
                p.set_morph("gcweighthip", -0.40);
                p.set_morph("gcweightmuffin", -0.40);
                p.set_morph("gcchestheight", -0.40);
                p.set_morph("gcweightupperarm", -0.20);
                p.set_morph("gcweightforearm", -0.20);
                p.set_morph("gcbreastspacing", 0.20);
                p.set_morph("gcheadscale", 0.08);
            }
            CharacterSlot::Lucia => {
                p.description = "Literal the Xbox title Lucia Look 0 (0x04ae0608) native fr1 (1.72m) reference shape.".into();
            }
            CharacterSlot::Jason => {
                p.description = "Literal the Xbox title Jason Look 0 (0xd9d8598e) native mr1 (1.82m) reference shape.".into();
            }
        }
        p
    }

    pub fn get_morph(&self, id: &str) -> f32 {
        self.morphs.get(id).copied().unwrap_or(0.0)
    }

    pub fn set_morph(&mut self, id: &str, value: f32) {
        if !value.is_finite() || value.abs() < 1e-4 {
            self.morphs.remove(id);
        } else {
            self.morphs.insert(id.to_owned(), (value * 1000.0).round() / 1000.0);
        }
    }

    /// Resolves `NormalTier::Auto` to a concrete normal-map tier from this preset's abs/muscle/fat sliders.
    pub fn resolved_normal_tier(&self) -> NormalTier {
        match self.normal_tier {
            NormalTier::Auto => {
                let abs = self.get_morph("gcmusclebelly").max(self.get_morph("gcmusclechest"));
                let avg_muscle = (self.get_morph("gcmusclebelly")
                    + self.get_morph("gcmusclechest")
                    + self.get_morph("gcmuscleback")
                    + self.get_morph("gcmuscleupperarm"))
                    * 0.25;
                let fat = (self.get_morph("gcweightbelly")
                    + self.get_morph("gcweightmuffin")
                    + self.get_morph("gcweightchest"))
                    / 3.0;
                if fat >= 0.65 && abs < 0.65 {
                    NormalTier::Heavy
                } else if avg_muscle >= 0.95 {
                    NormalTier::Bodybuilder
                } else if avg_muscle >= 0.80 {
                    NormalTier::Ripped
                } else if abs >= 0.70 || avg_muscle >= 0.65 {
                    NormalTier::SixPackAbs
                } else if abs >= 0.35 || avg_muscle >= 0.35 {
                    NormalTier::Athletic
                } else {
                    NormalTier::Smooth
                }
            }
            explicit => explicit,
        }
    }

    /// True if this preset has zero morph overrides, neutral bones, default details, and `Auto` normals.
    pub fn is_vanilla_passthrough(&self) -> bool {
        self.morphs.is_empty()
            && self.bones.is_neutral()
            && self.details.is_default()
            && matches!(self.normal_tier, NormalTier::Auto)
    }

    /// Enforces strict male/female separation:
    /// - `BodyGender::Female` presets can NEVER apply to Jason or male peds.
    /// - `BodyGender::Male` presets can NEVER apply to Lucia / Mandy / Vicky or female NPCs.
    /// - Legacy `BodyGender::Universal` presets created for Jason (name starting with `"Jason"` or
    ///   non-neutral male anatomy bones) are restricted to male peds, and those with female breast
    ///   morphs/bones are restricted to female peds.
    pub fn is_compatible_with_gender(&self, is_male: bool) -> bool {
        match self.gender {
            BodyGender::Female => !is_male,
            BodyGender::Male => is_male,
            BodyGender::Universal => {
                let has_male_bones = (self.bones.penis_length - 1.0).abs() >= 0.005
                    || (self.bones.penis_girth - 1.0).abs() >= 0.005
                    || (self.bones.penis_head - 1.0).abs() >= 0.005
                    || (self.bones.scrotum_size - 1.0).abs() >= 0.005;
                let lower = self.name.trim().to_ascii_lowercase();
                let named_male = lower.starts_with("jason ") || lower == "jason" || lower.contains("himbo");
                if has_male_bones || named_male {
                    return is_male;
                }
                let has_female_chest = self.get_morph("gcbreasts").abs() >= 0.005
                    || self.get_morph("gccleavage").abs() >= 0.005
                    || self.get_morph("gcplasticbreasts").abs() >= 0.005
                    || (self.bones.breast_bone_scale - 1.0).abs() >= 0.005;
                if has_female_chest {
                    return !is_male;
                }
                true
            }
        }
    }

    #[inline]
    pub fn is_compatible_with(&self, slot: CharacterSlot) -> bool {
        self.is_compatible_with_gender(slot.is_male())
    }
}

/// Per-character auto-load mapping (`mods/body_studio/assignments.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterAssignments {
    pub schema_version: u32,
    pub enabled: bool,
    /// Apply presets to world/VISF/cutscene NPCs matching Mandy/Vicky/Lucia/Jason, not just the active player.
    pub apply_to_npcs: bool,
    /// Optional revision counter bumped on every save to guarantee instant hot-reload in-game.
    pub revision: u64,
    /// Character ID (`mandy`, `vicky`, `lucia`, `jason`) -> preset slug (file stem without `.json`, or `""` for stock).
    pub characters: BTreeMap<String, String>,
}

impl Default for CharacterAssignments {
    fn default() -> Self {
        let mut characters = BTreeMap::new();
        for c in CharacterSlot::ALL {
            characters.insert(c.id().to_owned(), String::new());
        }
        Self {
            schema_version: 1,
            enabled: true,
            apply_to_npcs: true,
            revision: 1,
            characters,
        }
    }
}

impl CharacterAssignments {
    pub fn preset_for(&self, slot: CharacterSlot) -> &str {
        self.characters
            .get(slot.id())
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn set_preset(&mut self, slot: CharacterSlot, slug: impl Into<String>) {
        self.characters.insert(slot.id().to_owned(), slug.into());
        self.revision = self.revision.wrapping_add(1);
    }
}

/// Converts a human preset name into a clean filename slug (`"Curvy Hourglass"` -> `"curvy_hourglass"`).
pub fn slugify(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut prev_us = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_us = false;
        } else if !prev_us && !out.is_empty() {
            out.push('_');
            prev_us = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "custom_preset".into()
    } else {
        out
    }
}

/// Built-in starter presets shipped cleanly on first run (zero copyrighted assets).
pub fn builtin_starter_presets() -> Vec<(String, BodyPreset)> {
    let mut out = Vec::new();

    // 1. CBBE Curvy Hourglass (Female)
    // Tuned strictly inside the game's clean `LOD0_Body_Shapes_Female` + `Garment_Shapes` envelope:
    // builds round, lifted glutes & wide hips via `gcmusclebutt` + `gchipwidth` + `gcweighthip` +
    // moderate `gcweightbutt`/`gcbutt` (avoiding high `gcbutt` + `gcweightbutt` + deep negative
    // `gcweightmuffin` stacking, which creates a hard 90° upper-pelvis shelf in RAGE's rig).
    {
        let mut p = BodyPreset::stock("CBBE Curvy Hourglass", BodyGender::Female);
        p.description = "Classic CBBE curvy silhouette: fuller bust, snatched waist, wide hips & lifted glutes.".into();
        p.normal_tier = NormalTier::Auto;
        p.set_morph("gcbreasts", 0.85);
        p.set_morph("gcplasticbreasts", 0.25);
        p.set_morph("gcbreastheight", 0.20);
        p.set_morph("gcbreastspacing", -0.20);
        p.set_morph("gccleavage", 0.45);
        p.set_morph("gcbutt", 0.05);
        p.set_morph("gcweightbutt", 0.40);
        p.set_morph("gcmusclebutt", 0.85);
        p.set_morph("gchipwidth", 0.80);
        p.set_morph("gcweighthip", 0.65);
        p.set_morph("gcweightthigh", 0.60);
        p.set_morph("gcweightmuffin", -0.20);
        p.set_morph("gcweightbelly", -0.45);
        p.set_morph("gcmusclebelly", 0.25);
        out.push(("cbbe_curvy_hourglass".into(), p));
    }

    // 2. Fit Athletic Six-Pack (Female)
    {
        let mut p = BodyPreset::stock("Fit Athletic Six-Pack", BodyGender::Female);
        p.description = "Toned athletic physique with defined six-pack abs, firm glutes & lean waist.".into();
        p.normal_tier = NormalTier::SixPackAbs;
        p.set_morph("gcbreasts", 0.45);
        p.set_morph("gcbreastheight", 0.40);
        p.set_morph("gcbutt", 0.25);
        p.set_morph("gcmusclebutt", 0.90);
        p.set_morph("gchipwidth", 0.35);
        p.set_morph("gcweightmuffin", -0.50);
        p.set_morph("gcweightbelly", -0.70);
        p.set_morph("gcmusclebelly", 0.95);
        p.set_morph("gcmusclemuffin", 0.85);
        p.set_morph("gcmusclethigh", 0.75);
        p.set_morph("gcmusclecalf", 0.65);
        p.set_morph("gcmuscleupperarm", 0.55);
        p.set_morph("gcmusclebiceps", 0.60);
        p.set_morph("gcmuscleshoulder", 0.55);
        p.set_morph("gcmuscleback", 0.65);
        out.push(("fit_athletic_sixpack".into(), p));
    }

    // 2b. Lucia Steroid Bodybuilder (Lv5 — exact retail Chapter 4 "Making Gainz" kit 0x60b2aa8f / 0x71d41a06)
    {
        let mut p = BodyPreset::stock("Lucia Steroid Bodybuilder (Lv5)", BodyGender::Female);
        p.author = "Rockstar the Xbox title (Lv5 Steroid Kit)".into();
        p.description = "Exact retail the Xbox title Chapter 4 'Making Gainz' Muscle Level 5 steroid physique (kit 0x60b2aa8f) + native 0x88b37d85 Bodybuilder vascular normal maps.".into();
        p.normal_tier = NormalTier::Bodybuilder;
        p.set_morph("gcbreasts", -0.30);
        p.set_morph("gcbreastheight", 0.40);
        p.set_morph("gcweightbutt", 0.08);
        p.set_morph("gcweighthip", 0.20);
        p.set_morph("gcweightthigh", 0.10);
        p.set_morph("gcweightupperarm", -0.40);
        p.set_morph("gcmuscleback", 1.00);
        p.set_morph("gcmusclebelly", 1.00);
        p.set_morph("gcmusclemuffin", 1.00);
        p.set_morph("gcmusclecalf", 1.00);
        p.set_morph("gcmusclethigh", 0.70);
        p.set_morph("gcmusclebutt", 0.60);
        p.set_morph("gcmuscleneck", 0.60);
        p.set_morph("gcmuscleupperarm", 0.60);
        p.set_morph("gcmuscleshoulder", 0.50);
        p.set_morph("gcmuscleforearm", 0.50);
        p.set_morph("gcmusclechest", 0.25);
        out.push(("lucia_steroid_bodybuilder_lv5".into(), p));
    }

    // 2c. Female Jacked Bodybuilder (Uncapped — massive cut quads, broad delts/arms/lats + Lv5 vascularity)
    {
        let mut p = BodyPreset::stock("Female Jacked Bodybuilder", BodyGender::Female);
        p.description = "Extreme buff female bodybuilder silhouette: massive cut quads, wide delts & lats, thick muscular arms, razor-sharp six-pack abs & Lv5 vascularity.".into();
        p.uncapped = true;
        p.normal_tier = NormalTier::Bodybuilder;
        p.set_morph("gcbreasts", 0.35);
        p.set_morph("gcbreastheight", 0.30);
        p.set_morph("gcmusclechest", 0.85);
        p.set_morph("gcmuscleshoulder", 1.25);
        p.set_morph("gcweightshoulder", 0.60);
        p.set_morph("gcmuscleback", 1.25);
        p.set_morph("gcweightback", 0.35);
        p.set_morph("gcmuscleneck", 0.90);
        p.set_morph("gcweightneck", 0.25);
        p.set_morph("gcmuscleupperarm", 1.30);
        p.set_morph("gcweightupperarm", 0.30);
        p.set_morph("gcmuscletriceps", 1.00);
        p.set_morph("gcmuscleforearm", 1.05);
        p.set_morph("gcweightforearm", 0.25);
        p.set_morph("gcmusclebelly", 1.15);
        p.set_morph("gcmusclemuffin", 1.10);
        p.set_morph("gcweightbelly", -0.30);
        p.set_morph("gcweightmuffin", -0.30);
        p.set_morph("gcmusclebutt", 1.05);
        p.set_morph("gcweightbutt", 0.30);
        p.set_morph("gchipwidth", 0.40);
        p.set_morph("gcmusclethigh", 1.35);
        p.set_morph("gcweightthigh", 0.55);
        p.set_morph("gcmusclecalf", 1.10);
        p.set_morph("gcweightcalf", 0.30);
        out.push(("female_jacked_bodybuilder".into(), p));
    }

    // 3. Bombshell Voluptuous (Female — Uncapped)
    {
        let mut p = BodyPreset::stock("Bombshell Voluptuous", BodyGender::Female);
        p.description = "Ultra-curvy bombshell preset pushing the game's native rig cleanly without pelvis shelf distortion.".into();
        p.uncapped = true;
        p.normal_tier = NormalTier::Auto;
        p.set_morph("gcbreasts", 1.10);
        p.set_morph("gcplasticbreasts", 0.40);
        p.set_morph("gcbreastheight", 0.25);
        p.set_morph("gcbreastspacing", -0.25);
        p.set_morph("gccleavage", 0.70);
        p.set_morph("gcbutt", 0.10);
        p.set_morph("gcweightbutt", 0.50);
        p.set_morph("gcmusclebutt", 1.00);
        p.set_morph("gchipwidth", 1.00);
        p.set_morph("gcweighthip", 0.90);
        p.set_morph("gcweightthigh", 0.85);
        p.set_morph("gcweightmuffin", -0.15);
        p.set_morph("gcweightbelly", -0.40);
        p.bones.breast_bone_scale = 1.03;
        p.bones.butt_bone_scale = 1.00;
        out.push(("bombshell_voluptuous".into(), p));
    }

    // 4. Slim Petite (Female)
    {
        let mut p = BodyPreset::stock("Slim Petite", BodyGender::Female);
        p.description = "Slender, petite frame with light curves and narrow waist.".into();
        p.normal_tier = NormalTier::Smooth;
        p.set_morph("gcbreasts", 0.15);
        p.set_morph("gcbreastheight", 0.35);
        p.set_morph("gcweightbutt", -0.20);
        p.set_morph("gcweighthip", -0.25);
        p.set_morph("gcweightthigh", -0.35);
        p.set_morph("gcweightmuffin", -0.60);
        p.set_morph("gcweightbelly", -0.65);
        p.set_morph("gcweightupperarm", -0.35);
        p.set_morph("gcweightshoulder", -0.30);
        out.push(("slim_petite".into(), p));
    }

    // 5. Thick & Soft BBW (Female)
    {
        let mut p = BodyPreset::stock("Thick & Soft Curves", BodyGender::Female);
        p.description = "Full-figured curvy preset using the game's heavy female morphs & normal maps cleanly.".into();
        p.uncapped = true;
        p.normal_tier = NormalTier::Heavy;
        p.set_morph("gcbreasts", 1.05);
        p.set_morph("gcweightchest", 0.80);
        p.set_morph("gcbutt", 0.25);
        p.set_morph("gcweightbutt", 0.90);
        p.set_morph("gchipwidth", 0.90);
        p.set_morph("gcweighthip", 1.05);
        p.set_morph("gcweightthigh", 1.05);
        p.set_morph("gcweightcalf", 0.80);
        p.set_morph("gcweightbelly", 0.75);
        p.set_morph("gcweightmuffin", 0.75);
        p.set_morph("gcweightupperarm", 0.65);
        p.set_morph("gcweightback", 0.80);
        out.push(("thick_soft_curves".into(), p));
    }

    // 6. Fit Fantasy Body v3 - Preset (Female, imported from Skyrim CBBE 3BBB Body Amazing)
    {
        let mut p = BodyPreset::stock("Fit Fantasy Body v3 - Preset", BodyGender::Female);
        p.author = "Imported from Skyrim (CBBE 3BBB Body Amazing)".into();
        p.description = "Calibrated 1:1 from Skyrim BodySlide XML preset 'Fit Fantasy Body v3 - Preset' (set: CBBE 3BBB Body Amazing).".into();
        p.normal_tier = NormalTier::Auto;
        p.set_morph("gcbreastheight", 0.206);
        p.set_morph("gcbreasts", 0.756);
        p.set_morph("gcbreastspacing", 0.053);
        p.set_morph("gcchestheight", -0.074);
        p.set_morph("gchipheight", -0.036);
        p.set_morph("gcmusclebiceps", 0.16);
        p.set_morph("gcmusclebutt", 0.658);
        p.set_morph("gcmuscletriceps", 0.11);
        p.set_morph("gcmuscleupperarm", 0.14);
        p.set_morph("gcplasticbreasts", 0.394);
        p.set_morph("gcweightback", 0.035);
        p.set_morph("gcweightbelly", 0.039);
        p.set_morph("gcweightbutt", 0.286);
        p.set_morph("gcweightcalf", 0.359);
        p.set_morph("gcweightchest", 0.2);
        p.set_morph("gcweighthip", 0.414);
        p.set_morph("gcweightmuffin", -0.45);
        p.set_morph("gcweightshoulder", 0.369);
        p.set_morph("gcweightthigh", 0.238);
        p.set_morph("gcweightupperarm", 0.155);
        out.push(("fit_fantasy_body_v3_preset".into(), p));
    }

    // 7. Vicky Custom (Female)
    {
        let mut p = BodyPreset::stock("Vicky Custom", BodyGender::Female);
        p.description = "Ultra-curvy bombshell preset pushing the game's native rig cleanly without pelvis shelf distortion.".into();
        p.normal_tier = NormalTier::Smooth;
        p.set_morph("gcbreastheight", 0.35);
        p.set_morph("gcbreasts", 1.9);
        p.set_morph("gcbreastspacing", -0.15);
        p.set_morph("gcbutt", 1.5);
        p.set_morph("gccleavage", 0.9);
        p.set_morph("gchipwidth", 0.1);
        p.set_morph("gcmusclebelly", 1.0);
        p.set_morph("gcmusclebutt", 1.0);
        p.set_morph("gcplasticbreasts", 0.4);
        p.set_morph("gcweightbelly", -0.4);
        p.set_morph("gcweightbutt", 0.5);
        p.set_morph("gcweightchest", -0.1);
        p.set_morph("gcweighthip", 0.9);
        p.set_morph("gcweightmuffin", -0.15);
        p.set_morph("gcweightthigh", 0.85);
        p.bones.breast_bone_scale = 1.03;
        out.push(("vicky_custom".into(), p));
    }

    // --- Male Starter Presets (Jason — strictly isolated to Male slots) ---

    // 8. Jason Shredded Athletic (Male)
    {
        let mut p = BodyPreset::stock("Jason Shredded Athletic", BodyGender::Male);
        p.description = "Chiseled athletic physique for Jason: defined six-pack abs, sculpted pecs, broad delts & lean waist.".into();
        p.normal_tier = NormalTier::SixPackAbs;
        p.set_morph("gcmusclechest", 0.85);
        p.set_morph("gcmuscleshoulder", 0.80);
        p.set_morph("gcweightshoulder", 0.25);
        p.set_morph("gcmuscleback", 0.85);
        p.set_morph("gcmuscleneck", 0.55);
        p.set_morph("gcmuscleupperarm", 0.80);
        p.set_morph("gcmusclebiceps", 0.85);
        p.set_morph("gcmuscletriceps", 0.80);
        p.set_morph("gcmuscleforearm", 0.65);
        p.set_morph("gcmusclebelly", 0.95);
        p.set_morph("gcmusclemuffin", 0.85);
        p.set_morph("gcweightbelly", -0.55);
        p.set_morph("gcweightmuffin", -0.55);
        p.set_morph("gcmusclebutt", 0.70);
        p.set_morph("gcmusclethigh", 0.75);
        p.set_morph("gcmusclecalf", 0.65);
        out.push(("jason_shredded_athletic".into(), p));
    }

    // 9. Jason Muscular Bulk (Male)
    {
        let mut p = BodyPreset::stock("Jason Muscular Bulk", BodyGender::Male);
        p.description = "Heavy gym / bodybuilder mass for Jason: thick pecs, wide lats & traps, big arms and strong quads.".into();
        p.uncapped = true;
        p.normal_tier = NormalTier::SixPackAbs;
        p.set_morph("gcmusclechest", 1.20);
        p.set_morph("gcweightchest", 0.40);
        p.set_morph("gcmuscleshoulder", 1.15);
        p.set_morph("gcweightshoulder", 0.55);
        p.set_morph("gcmuscleback", 1.15);
        p.set_morph("gcweightback", 0.35);
        p.set_morph("gcmuscleneck", 0.90);
        p.set_morph("gcweightneck", 0.30);
        p.set_morph("gcmuscleupperarm", 1.15);
        p.set_morph("gcweightupperarm", 0.35);
        p.set_morph("gcmusclebiceps", 1.20);
        p.set_morph("gcmuscletriceps", 1.10);
        p.set_morph("gcmuscleforearm", 0.95);
        p.set_morph("gcweightforearm", 0.25);
        p.set_morph("gcmusclebelly", 0.85);
        p.set_morph("gcmusclemuffin", 0.75);
        p.set_morph("gcweightbelly", -0.20);
        p.set_morph("gcweightmuffin", -0.25);
        p.set_morph("gcmusclebutt", 0.85);
        p.set_morph("gcmusclethigh", 1.05);
        p.set_morph("gcweightthigh", 0.35);
        p.set_morph("gcmusclecalf", 0.90);
        out.push(("jason_muscular_bulk".into(), p));
    }

    // 10. Jason Lean Runner (Male)
    {
        let mut p = BodyPreset::stock("Jason Lean Runner", BodyGender::Male);
        p.description = "Slim, wiry athletic build for Jason with clean tone and zero excess bulk.".into();
        p.normal_tier = NormalTier::Athletic;
        p.set_morph("gcmusclechest", 0.40);
        p.set_morph("gcweightchest", -0.35);
        p.set_morph("gcmuscleshoulder", 0.35);
        p.set_morph("gcweightshoulder", -0.25);
        p.set_morph("gcmuscleback", 0.40);
        p.set_morph("gcmusclebiceps", 0.35);
        p.set_morph("gcweightupperarm", -0.35);
        p.set_morph("gcmusclebelly", 0.55);
        p.set_morph("gcmusclemuffin", 0.45);
        p.set_morph("gcweightbelly", -0.65);
        p.set_morph("gcweightmuffin", -0.65);
        p.set_morph("gcweightthigh", -0.30);
        p.set_morph("gcmusclethigh", 0.45);
        p.set_morph("gcmusclecalf", 0.50);
        out.push(("jason_lean_runner".into(), p));
    }

    // 11. Jason Heavy Brawler (Male)
    {
        let mut p = BodyPreset::stock("Jason Heavy Brawler", BodyGender::Male);
        p.description = "Thick powerlifter / brawler frame for Jason using the game's native heavy male normal maps.".into();
        p.normal_tier = NormalTier::Heavy;
        p.set_morph("gcmusclechest", 0.70);
        p.set_morph("gcweightchest", 0.75);
        p.set_morph("gcmuscleshoulder", 0.80);
        p.set_morph("gcweightshoulder", 0.75);
        p.set_morph("gcmuscleback", 0.75);
        p.set_morph("gcweightback", 0.75);
        p.set_morph("gcmuscleneck", 0.65);
        p.set_morph("gcweightneck", 0.55);
        p.set_morph("gcmuscleupperarm", 0.70);
        p.set_morph("gcweightupperarm", 0.65);
        p.set_morph("gcmusclebiceps", 0.60);
        p.set_morph("gcweightforearm", 0.50);
        p.set_morph("gcweightbelly", 0.75);
        p.set_morph("gcweightmuffin", 0.65);
        p.set_morph("gcweighthip", 0.45);
        p.set_morph("gcweightthigh", 0.65);
        p.set_morph("gcmusclethigh", 0.60);
        p.set_morph("gcweightcalf", 0.55);
        out.push(("jason_heavy_brawler".into(), p));
    }

    // 12. Jason Hung Alpha (Male — Athletic + Enhanced Anatomy)
    {
        let mut p = BodyPreset::stock("Jason Hung Alpha", BodyGender::Male);
        p.description = "Sculpted athletic physique for Jason paired with enhanced male anatomy bone scaling (composes on top of VISF).".into();
        p.normal_tier = NormalTier::SixPackAbs;
        p.set_morph("gcmusclechest", 0.90);
        p.set_morph("gcmuscleshoulder", 0.85);
        p.set_morph("gcweightshoulder", 0.30);
        p.set_morph("gcmuscleback", 0.90);
        p.set_morph("gcmuscleneck", 0.65);
        p.set_morph("gcmuscleupperarm", 0.85);
        p.set_morph("gcmusclebiceps", 0.90);
        p.set_morph("gcmuscletriceps", 0.85);
        p.set_morph("gcmuscleforearm", 0.70);
        p.set_morph("gcmusclebelly", 0.95);
        p.set_morph("gcmusclemuffin", 0.85);
        p.set_morph("gcweightbelly", -0.50);
        p.set_morph("gcweightmuffin", -0.50);
        p.set_morph("gcmusclebutt", 0.75);
        p.set_morph("gcmusclethigh", 0.80);
        p.set_morph("gcmusclecalf", 0.70);
        p.bones.penis_length = 1.35;
        p.bones.penis_girth = 1.25;
        p.bones.penis_head = 1.15;
        p.bones.scrotum_size = 1.20;
        out.push(("jason_hung_alpha".into(), p));
    }

    out
}

/// BodySlide-style Outfit Refit / Anti-Clip profile (`mods/body_studio/garment_refit.json`).
/// Shared between VI BodySlide Studio (geometric cloth conform + live `GM_*` preview)
/// and `vi_body.dll` (live fused-skeleton `GM_U01_*` / `GM_L01_*` garment surface expansion in-game).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GarmentRefitConfig {
    pub schema_version: u32,
    /// Enable automatic anti-clip cloth conform in Studio and `GM_*` refit in-game.
    pub enabled: bool,
    /// Minimum skin-to-cloth clearance in millimeters (`0.0..=10.0`, default `2.5 mm`).
    pub clearance_mm: f32,
    /// Laplacian fabric smoothing iterations after anti-clip push-out (`0..=6`, default `3`).
    pub smooth_iters: u32,
    /// Extra per-zone outward garment expansion (`0.0..=1.0`, `0.0` = automatic from body morphs).
    pub chest_push: f32,
    pub butt_push: f32,
    pub waist_push: f32,
    pub thigh_push: f32,
}

impl Default for GarmentRefitConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            enabled: true,
            clearance_mm: 2.5,
            smooth_iters: 3,
            chest_push: 0.0,
            butt_push: 0.0,
            waist_push: 0.0,
            thigh_push: 0.0,
        }
    }
}

/// OBody real-time NPC body-switcher & optional world auto-distribution configuration
/// (`mods/body_studio/obody.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObodyConfig {
    pub schema_version: u32,
    /// Master switch for the stare-at-NPC keybind & OBody picker window.
    pub enabled: bool,
    /// Win32 virtual-key code for opening the OBody preset window (default `0x4F` = `'O'`).
    /// `0` disables the keyboard trigger.
    pub kb_key_vk: i32,
    /// Optional Win32 modifier VK (`0` = none, `0x10` = Shift, `0x11` = Ctrl, `0x12` = Alt).
    pub kb_modifier_vk: i32,
    /// XInput gamepad modifier mask (default `0x0100` = `LB`). `0` = single button.
    pub pad_modifier: u16,
    /// XInput gamepad button mask (default `0x0002` = `D-Pad Down`). `0` = disabled.
    pub pad_button: u16,
    /// Keep the single targeted NPC standing still while browsing presets in the OBody window.
    pub hold_npc_still: bool,
    /// Maximum distance in meters for stare-at-NPC camera targeting (`4.0..=25.0`, default `12.0`).
    pub max_target_dist_m: f32,
    /// Optional Skyrim OBody NG style world auto-distribution onto spawned ambient female NPCs.
    pub auto_distribute: bool,
    /// Preset slugs excluded from world auto-distribution.
    pub auto_distribute_blacklist: Vec<String>,
    /// Persistent per-NPC-model preset overrides keyed by lowercase hex `model_key64`
    /// (e.g. `"0x60c2ed33168ca0ab"` -> `"cbbe_curvy_hourglass"`).
    pub npc_model_assignments: BTreeMap<String, String>,
}

impl Default for ObodyConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            enabled: true,
            kb_key_vk: 0x4F, // 'O'
            kb_modifier_vk: 0,
            pad_modifier: 0x0100, // XINPUT_GAMEPAD_LEFT_SHOULDER (LB)
            pad_button: 0x0002,   // XINPUT_GAMEPAD_DPAD_DOWN
            hold_npc_still: true,
            max_target_dist_m: 12.0,
            auto_distribute: false,
            auto_distribute_blacklist: Vec::new(),
            npc_model_assignments: BTreeMap::new(),
        }
    }
}

impl ObodyConfig {
    #[inline]
    pub fn format_model_key(model_key: u64) -> String {
        format!("{model_key:#018x}")
    }

    pub fn preset_for_model(&self, model_key: u64) -> Option<&str> {
        let k = Self::format_model_key(model_key);
        self.npc_model_assignments
            .get(&k)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    pub fn set_preset_for_model(&mut self, model_key: u64, slug: Option<String>) {
        let k = Self::format_model_key(model_key);
        match slug {
            Some(s) if !s.trim().is_empty() => {
                self.npc_model_assignments.insert(k, slugify(&s));
            }
            _ => {
                self.npc_model_assignments.remove(&k);
            }
        }
    }
}

/// Manages `<larp_root>/mods/body_studio/` on disk (presets + per-character assignments + garment refit + OBody).
#[derive(Clone, Debug)]
pub struct BodyStore {
    root: PathBuf,
}

impl BodyStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn presets_dir(&self) -> PathBuf {
        self.root.join("presets")
    }

    pub fn assignments_path(&self) -> PathBuf {
        self.root.join("assignments.json")
    }

    pub fn live_preview_path(&self) -> PathBuf {
        self.root.join("live_preview.json")
    }

    pub fn garment_refit_path(&self) -> PathBuf {
        self.root.join("garment_refit.json")
    }

    pub fn obody_config_path(&self) -> PathBuf {
        self.root.join("obody.json")
    }

    pub fn load_obody_config(&self) -> ObodyConfig {
        fs::read_to_string(self.obody_config_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_obody_config(&self, cfg: &ObodyConfig) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(|e| format!("mkdir: {e}"))?;
        write_json_atomic(&self.obody_config_path(), cfg)
    }

    pub fn load_garment_refit(&self) -> GarmentRefitConfig {
        fs::read_to_string(self.garment_refit_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_garment_refit(&self, cfg: &GarmentRefitConfig) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(|e| format!("mkdir: {e}"))?;
        write_json_atomic(&self.garment_refit_path(), cfg)
    }

    /// Creates directories and writes missing built-in starter presets additively:
    /// - Seeds built-in female starters if the folder has 0 female presets.
    /// - Seeds built-in male starters if the folder has 0 male presets (so upgrades from
    ///   Women-Only v1.0.2 automatically gain Jason's starters without touching existing presets!).
    pub fn ensure_initialized(&self) -> Result<(), String> {
        fs::create_dir_all(self.presets_dir()).map_err(|e| format!("create presets dir: {e}"))?;
        let existing = self.load_all_presets();
        let has_female = existing.values().any(|p| p.gender == BodyGender::Female);
        let has_male = existing.values().any(|p| p.gender == BodyGender::Male);
        if !has_female || !has_male {
            for (slug, preset) in builtin_starter_presets() {
                let want = (preset.gender == BodyGender::Female && !has_female)
                    || (preset.gender == BodyGender::Male && !has_male);
                if want && !existing.contains_key(&slug) {
                    let _ = self.save_preset(&slug, &preset);
                }
            }
        }
        if !self.assignments_path().is_file() {
            let _ = self.save_assignments(&CharacterAssignments::default());
        }
        Ok(())
    }

    pub fn list_preset_slugs(&self) -> Vec<String> {
        let Ok(rd) = fs::read_dir(self.presets_dir()) else {
            return Vec::new();
        };
        let mut slugs: Vec<String> = rd
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
                    p.file_stem().map(|s| s.to_string_lossy().into_owned())
                } else {
                    None
                }
            })
            .collect();
        slugs.sort();
        slugs
    }

    pub fn load_all_presets(&self) -> BTreeMap<String, BodyPreset> {
        let mut map = BTreeMap::new();
        for slug in self.list_preset_slugs() {
            if let Ok(p) = self.load_preset(&slug) {
                map.insert(slug, p);
            }
        }
        map
    }

    pub fn preset_path(&self, slug: &str) -> PathBuf {
        self.presets_dir().join(format!("{}.json", slugify(slug)))
    }

    pub fn load_preset(&self, slug: &str) -> Result<BodyPreset, String> {
        let path = self.preset_path(slug);
        let text = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("parse {}: {e}", path.display()))
    }

    pub fn save_preset(&self, slug: &str, preset: &BodyPreset) -> Result<PathBuf, String> {
        fs::create_dir_all(self.presets_dir()).map_err(|e| format!("mkdir: {e}"))?;
        let path = self.preset_path(slug);
        write_json_atomic(&path, preset)?;
        Ok(path)
    }

    pub fn delete_preset(&self, slug: &str) -> Result<(), String> {
        let path = self.preset_path(slug);
        if path.is_file() {
            fs::remove_file(&path).map_err(|e| format!("delete {}: {e}", path.display()))?;
        }
        Ok(())
    }

    pub fn load_assignments(&self) -> CharacterAssignments {
        let path = self.assignments_path();
        fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_assignments(&self, a: &CharacterAssignments) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(|e| format!("mkdir: {e}"))?;
        write_json_atomic(&self.assignments_path(), a)
    }

    /// Computes a lightweight change fingerprint across `assignments.json` and all preset `.json` files
    /// so the in-game runtime detects external edits from `VI-BodySlide-Studio.exe` in <1 ms.
    pub fn fingerprint(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x0100_0000_01b3);
        };
        let mut hash_file = |p: &Path| {
            if let Ok(m) = fs::metadata(p) {
                mix(m.len());
                if let Ok(t) = m.modified() {
                    if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                        mix(d.as_secs());
                        mix(u64::from(d.subsec_nanos()));
                    }
                }
            }
        };
        hash_file(&self.assignments_path());
        hash_file(&self.live_preview_path());
        hash_file(&self.garment_refit_path());
        hash_file(&self.obody_config_path());
        if let Ok(rd) = fs::read_dir(self.presets_dir()) {
            let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            paths.sort();
            for p in paths {
                if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
                    hash_file(&p);
                }
            }
        }
        h
    }
}

/// Optional real-time preview file written by `VI-BodySlide-Studio.exe` while Live Sync is enabled.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LivePreviewPayload {
    pub active: bool,
    pub target: CharacterSlot,
    pub revision: u64,
    pub preset: BodyPreset,
}

impl BodyStore {
    pub fn write_live_preview(&self, payload: &LivePreviewPayload) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(|e| format!("mkdir: {e}"))?;
        write_json_atomic(&self.live_preview_path(), payload)
    }

    pub fn clear_live_preview(&self) {
        let _ = fs::remove_file(self.live_preview_path());
    }

    pub fn load_live_preview(&self) -> Option<LivePreviewPayload> {
        let text = fs::read_to_string(self.live_preview_path()).ok()?;
        let p: LivePreviewPayload = serde_json::from_str(&text).ok()?;
        p.active.then_some(p)
    }
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value).map_err(|e| format!("serialize: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json.as_bytes()).map_err(|e| format!("write tmp: {e}"))?;
    // On Windows, `rename` fails if destination exists; remove or retry safely.
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    }
    Ok(())
}

/// Finds a native morph channel definition by its string ID (e.g. `"gcbreasts"`).
pub fn find_morph_channel(id: &str) -> Option<&'static NativeMorphChannel> {
    NATIVE_MORPH_CHANNELS.iter().find(|c| c.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_channel_ids_and_hashes() {
        let mut ids = std::collections::HashSet::new();
        let mut exprs = std::collections::HashSet::new();
        for ch in NATIVE_MORPH_CHANNELS {
            assert!(ids.insert(ch.id), "duplicate id {}", ch.id);
            assert!(exprs.insert(ch.expr_hash), "duplicate expr {:#x}", ch.expr_hash);
            assert!(ch.std_min <= ch.std_max);
            assert!(ch.ext_min <= ch.std_min && ch.ext_max >= ch.std_max);
        }
        assert!(NATIVE_MORPH_CHANNELS.len() >= 35);
    }

    #[test]
    fn preset_roundtrip_and_auto_tier() {
        let presets = builtin_starter_presets();
        assert!(presets.len() >= 7);
        for (slug, p) in &presets {
            let s = serde_json::to_string(p).unwrap();
            let back: BodyPreset = serde_json::from_str(&s).unwrap();
            assert_eq!(p, &back, "roundtrip mismatch for {slug}");
        }
        let mut auto_abs = BodyPreset::stock("Abs Test", BodyGender::Female);
        auto_abs.set_morph("gcmusclebelly", 0.9);
        assert_eq!(auto_abs.resolved_normal_tier(), NormalTier::SixPackAbs);

        let mut auto_heavy = BodyPreset::stock("Heavy Test", BodyGender::Female);
        auto_heavy.set_morph("gcweightbelly", 0.9);
        auto_heavy.set_morph("gcweightmuffin", 0.8);
        auto_heavy.set_morph("gcweightchest", 0.8);
        assert_eq!(auto_heavy.resolved_normal_tier(), NormalTier::Heavy);

        let mut auto_ripped = BodyPreset::stock("Ripped Test", BodyGender::Female);
        for id in ["gcmusclebelly", "gcmusclechest", "gcmuscleback", "gcmuscleupperarm"] {
            auto_ripped.set_morph(id, 0.85);
        }
        assert_eq!(auto_ripped.resolved_normal_tier(), NormalTier::Ripped);

        let mut auto_bb = BodyPreset::stock("Bodybuilder Test", BodyGender::Female);
        for id in ["gcmusclebelly", "gcmusclechest", "gcmuscleback", "gcmuscleupperarm"] {
            auto_bb.set_morph(id, 1.0);
        }
        assert_eq!(auto_bb.resolved_normal_tier(), NormalTier::Bodybuilder);

        assert!(presets.iter().any(|(s, p)| s == "lucia_steroid_bodybuilder_lv5"
            && p.normal_tier == NormalTier::Bodybuilder
            && p.is_compatible_with(CharacterSlot::Lucia)
            && !p.is_compatible_with(CharacterSlot::Jason)));
        assert!(presets.iter().any(|(s, p)| s == "female_jacked_bodybuilder"
            && p.normal_tier == NormalTier::Bodybuilder
            && p.uncapped
            && p.is_compatible_with(CharacterSlot::Lucia)
            && !p.is_compatible_with(CharacterSlot::Jason)));

        // Strict male/female preset isolation
        let fem = presets.iter().find(|(_, p)| p.gender == BodyGender::Female).unwrap();
        let mal = presets.iter().find(|(_, p)| p.gender == BodyGender::Male).unwrap();
        assert!(fem.1.is_compatible_with(CharacterSlot::Lucia));
        assert!(fem.1.is_compatible_with(CharacterSlot::Mandy));
        assert!(fem.1.is_compatible_with(CharacterSlot::Vicky));
        assert!(!fem.1.is_compatible_with(CharacterSlot::Jason));
        assert!(mal.1.is_compatible_with(CharacterSlot::Jason));
        assert!(!mal.1.is_compatible_with(CharacterSlot::Lucia));
        assert!(!mal.1.is_compatible_with(CharacterSlot::Mandy));
        assert!(!mal.1.is_compatible_with(CharacterSlot::Vicky));
    }

    #[test]
    fn ensure_initialized_seeds_missing_male_starters_additively() {
        let dir = std::env::temp_dir().join(format!(
            "vi_body_core_additive_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let store = BodyStore::new(dir.clone());
        fs::create_dir_all(store.presets_dir()).unwrap();

        // Simulate an existing v1.0.2 female-only install with one custom female preset.
        let mut custom = BodyPreset::stock("My Lucia Custom", BodyGender::Female);
        custom.set_morph("gcbreasts", 0.77);
        store.save_preset("my_lucia_custom", &custom).unwrap();

        // Running ensure_initialized should seed all built-in male starters WITHOUT overwriting
        // or deleting existing female presets (and without adding extra female starters since a
        // female preset already exists).
        store.ensure_initialized().unwrap();

        let loaded = store.load_all_presets();
        assert_eq!(
            loaded.get("my_lucia_custom").unwrap().get_morph("gcbreasts"),
            0.77
        );
        let male_count = loaded
            .values()
            .filter(|p| p.gender == BodyGender::Male)
            .count();
        assert!(male_count >= 5, "should seed all male starter presets additively");
        assert!(loaded.contains_key("jason_shredded_athletic"));
        assert!(loaded.contains_key("jason_hung_alpha"));
        assert_eq!(
            loaded.values().filter(|p| p.gender == BodyGender::Female).count(),
            1,
            "should not touch or re-seed female presets when female presets already exist"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn body_details_sweat_and_oil_pack_and_signatures() {
        let mut d = BodyDetails::default();
        assert!(d.is_default());
        assert_eq!(d.pack_u64(), 0);
        assert_eq!(d.skin_overlay_sig(), 0);

        // Sweat is live per-frame (does NOT dirty skin_overlay_sig, does make is_default false).
        d.body_sweat = 0.75;
        assert!(!d.is_default());
        assert_eq!(d.skin_overlay_sig(), 0);
        let u1 = BodyDetails::unpack_u64(d.pack_u64());
        assert!((u1.body_sweat - 0.75).abs() < 1e-4);
        assert_eq!(u1.body_oil, 0.0);

        // Oil IS a Mode 7 skin overlay (dirties skin_overlay_sig, preserves all other fields).
        d.body_oil = 0.85;
        d.cellulite = 0.40;
        d.tanlines_style = TanlinesStyle::Bikini;
        d.tanlines = 0.60;
        d.pubic_hair_style = PubicHairStyle::Natural;
        d.armpit_hair_color = HairColorChoice::Auburn;
        let bits = d.pack_u64();
        let u2 = BodyDetails::unpack_u64(bits);
        assert!((u2.body_oil - 0.85).abs() < 1e-4);
        assert!((u2.body_sweat - 0.75).abs() < 1e-4);
        assert!((u2.cellulite - 0.40).abs() < 1e-4);
        assert_eq!(u2.tanlines_style, TanlinesStyle::Bikini);
        assert!((u2.tanlines - 0.60).abs() < 1e-4);
        assert_eq!(u2.pubic_hair_style, PubicHairStyle::Natural);
        assert_eq!(u2.armpit_hair_color, HairColorChoice::Auburn);
        assert_ne!(d.skin_overlay_sig(), 0);

        // Changing only sweat must NOT change skin_overlay_sig, while changing oil MUST.
        let mut d_more_sweat = d;
        d_more_sweat.body_sweat = 1.0;
        assert_eq!(d.skin_overlay_sig(), d_more_sweat.skin_overlay_sig());
        let mut d_more_oil = d;
        d_more_oil.body_oil = 0.30;
        assert_ne!(d.skin_overlay_sig(), d_more_oil.skin_overlay_sig());
    }

    #[test]
    fn obody_config_roundtrip_and_model_keys() {
        let mut cfg = ObodyConfig::default();
        assert_eq!(cfg.kb_key_vk, 0x4F);
        assert_eq!(cfg.pad_modifier, 0x0100);
        assert_eq!(cfg.pad_button, 0x0002);
        assert!(!cfg.auto_distribute);
        cfg.set_preset_for_model(0x60C2_ED33_168C_A0AB, Some("CBBE Curvy Hourglass".into()));
        assert_eq!(
            cfg.preset_for_model(0x60C2_ED33_168C_A0AB),
            Some("cbbe_curvy_hourglass")
        );
        let json = serde_json::to_string(&cfg).unwrap();
        let back: ObodyConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(cfg, back);
        cfg.set_preset_for_model(0x60C2_ED33_168C_A0AB, None);
        assert_eq!(cfg.preset_for_model(0x60C2_ED33_168C_A0AB), None);
    }
}
