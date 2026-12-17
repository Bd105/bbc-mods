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
    /// Tier 4 Ripped / Heavy Muscle (`0x0b4d677a` female; `0x6a43eee0` male `mr1`).
    Ripped,
    /// Tier 5 Bodybuilder / Steroid (*Making Gainz* `0x88b37d85` female; `0x9fa193c9` vascular male `mr1`).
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

/// Which channel of a [`FacepaintMaskLayer`] texture drives `PS_DecorationBlend` mask opacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacepaintMaskChannel {
    /// Native `decorations_*.ttpf` `BC7` RGBA `heads` (`UV0`) mask — alpha channel (`tex.a`)
    /// driven via `colours[0]` (`+0x60..+0x6F`) in `PS_DecorationBlend`.
    Alpha,
    /// `peds_loose.ttpf` `BC4_UNORM` (`skin_overlays` `UV1`) mask — red channel (`tex.r`)
    /// driven via `colours[1]` (`+0x70..+0x7F`) in `PS_DecorationBlend`.
    Red,
}

/// Single verified native head-UV mask layer used when rendering facepaint natively through
/// the Xbox title's `CPedDecoration` (`0x378AD10C` `heads`) / `PS_DecorationBlend` pipeline so ALL
/// retail makeup layers composite natively ON TOP of every facepaint style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FacepaintMaskLayer {
    pub mask_hash: u64,
    pub mask_channel: FacepaintMaskChannel,
    /// Affine `UV0 -> tex_uv` transform `[scale_u, scale_v, offset_u, offset_v]` written into
    /// `CPedDecorationLayer` `+0xE0..+0x110` (`u' = scale_u * u + offset_u`,
    /// `v' = scale_v * v + offset_v`).
    pub uv_transform: [f32; 4],
    pub default_srgb: [u8; 3],
    /// Tonal luminance multiplier applied when a custom [`FacepaintColor`] is chosen
    /// (preserves multi-tone depth on 2-layer Soot and 4-layer Camo patterns).
    pub custom_scale: f32,
}

/// Identity UV transform for textures authored directly in `heads` `UV0` (`decorations_*.ttpf`).
pub const FACEPAINT_UV_IDENTITY: [f32; 4] = [1.0, 1.0, 0.0, 0.0];

/// Exact landmark-measured affine mapping from `heads` `UV0` (`0x5420_5BFD_8BBB_99E8`) to
/// `skin_overlays` `UV1` (`peds_loose.ttpf`, `0xD209_F382_33AB_AB13`):
/// - Eyes: `UV0=(0.431/0.571, 0.314)` -> `UV1=(0.426/0.572, 0.380)` (`< 2.2px` residual at 1024px)
/// - Mouth: `UV0=(0.500, 0.495)` -> `UV1=(0.500, 0.584)` (`< 0.2px` residual at 1024px)
pub const FACEPAINT_UV0_TO_UV1: [f32; 4] = [1.041_385, 1.130_116, -0.020_693, 0.024_359];

/// Fits `0x26EA_BBCC_EAD6_F953` (pure smooth feathered radial disc in `decorations_3_3.ttpf`,
/// `A > 128` span `U=[0.225..0.811], V=[0.190..0.779]`) cleanly onto the exact `heads` `UV0`
/// face oval (`U=[0.158..0.842], V=[0.060..0.780]`, feathering to ~0 at the neck `V=0.90`).
pub const FACEPAINT_UV_SOLID_FACE_OVAL: [f32; 4] = [0.856_634, 0.819_227, 0.089_261, 0.140_299];

/// Verified native the Xbox title head-UV `BC4_UNORM` facepaint patterns rendered natively as Layer 0
/// of `CPedDecoration` (`0x378AD10C` `heads`) in `PS_DecorationBlend`. Works natively on BOTH
/// female (`fr1`: Lucia/Mandy/Vicky) and male (`mr1`: Jason) heads, lets ALL retail makeup
/// (eyeshadow, eyeliner, blush, foundation, lipstick, lip gloss, lip liner) draw on top of
/// every style, and replaces the floury Mode 8 powder normal with smooth cosmetic PBR finishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FacepaintStyle {
    #[default]
    Off,
    /// Clean solid full-face paint using the Xbox title's native eye/nostril/lip-cutout mask
    /// (`0xD209_F382_33AB_AB13` from `0x245E_9F05`) over the single-layer base `0xCD4F_7E49`,
    /// leaving lips completely unobstructed so native lipstick renders cleanly on top.
    #[serde(alias = "white_full_face")]
    FullFaceLipSafe,
    /// Full-face smeared paint covering the entire face (`0xCD4F_7E49`).
    #[serde(alias = "magenta_full_face")]
    FullFaceSmeared,
    /// Native multi-layer full-face mask paint with eye/nose/mouth cutouts (`0x245E_9F05`).
    FullFaceMask,
    /// Cheek & nose V-stripe (`0x8068_015D`, lip-safe).
    #[serde(
        alias = "white_v_stripe",
        alias = "blue_v_stripe",
        alias = "teal_v_stripe"
    )]
    VStripe,
    /// Forehead + cheeks + nose war paint (`0x73BD_E805`, lip-safe).
    #[serde(
        alias = "white_war_paint",
        alias = "blue_war_paint",
        alias = "teal_war_paint"
    )]
    WarPaint,
    /// Forehead + cheeks + nose + chin tribal facepaint (`0x5B96_B7B7`).
    #[serde(
        alias = "white_tribal",
        alias = "blue_tribal",
        alias = "teal_tribal"
    )]
    Tribal,
    /// Under-eye sports stripes (`0x9CD3_3A33`, lip-safe).
    #[serde(
        alias = "white_eye_stripes",
        alias = "blue_eye_stripes",
        alias = "teal_eye_stripes"
    )]
    EyeStripes,
    /// Vertical nose bridge stripe (`0x903C_A102`, lip-safe).
    #[serde(
        alias = "white_nose_stripe",
        alias = "blue_nose_stripe",
        alias = "teal_nose_stripe"
    )]
    NoseStripe,
    /// Beach nose zinc paint (`0x8612_8CAE`, lip-safe).
    #[serde(
        alias = "white_nose_zinc",
        alias = "blue_nose_zinc",
        alias = "teal_nose_zinc"
    )]
    NoseZinc,
    /// Lower-face paint (`0x9AB7_991A`).
    #[serde(alias = "white_lower_face", alias = "magenta_lower_face")]
    LowerFace,
    /// Jaw & chin paint (`0x014A_D5E4`).
    #[serde(alias = "black_jaw_paint")]
    JawPaint,
    /// Full-face soot / grunge war paint (`0x062B_10EE`).
    #[serde(alias = "black_full_face")]
    SootFullFace,
    /// 4-layer full-face tactical military camo (`0xFD5E_07C6`).
    CamoFull,
    /// Dark red blood splatter face (`0xE828_2AFE`).
    BloodSplatter,
    /// Mud park face splatter (`0x1034_938F`).
    MudPark,
}

impl FacepaintStyle {
    pub const ALL: [Self; 16] = [
        Self::Off,
        Self::FullFaceLipSafe,
        Self::FullFaceSmeared,
        Self::FullFaceMask,
        Self::VStripe,
        Self::WarPaint,
        Self::Tribal,
        Self::EyeStripes,
        Self::NoseStripe,
        Self::NoseZinc,
        Self::LowerFace,
        Self::JawPaint,
        Self::SootFullFace,
        Self::CamoFull,
        Self::BloodSplatter,
        Self::MudPark,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "None",
            Self::FullFaceLipSafe => "Full Face (Lip-Safe)",
            Self::FullFaceSmeared => "Full Face (Smeared)",
            Self::FullFaceMask => "Full-Face Mask",
            Self::VStripe => "Cheek V-Stripe",
            Self::WarPaint => "War Paint",
            Self::Tribal => "Tribal Face",
            Self::EyeStripes => "Under-Eye Stripes",
            Self::NoseStripe => "Nose Bridge Stripe",
            Self::NoseZinc => "Beach Nose Zinc",
            Self::LowerFace => "Lower Face",
            Self::JawPaint => "Jaw & Chin",
            Self::SootFullFace => "Soot / Grunge Face",
            Self::CamoFull => "Tactical Camo",
            Self::BloodSplatter => "Blood Splatter",
            Self::MudPark => "Mud Splatter",
        }
    }

    /// Returns the verified native head-UV mask layer(s), channel selector, UV transform, and
    /// default sRGB color(s) for rendering this facepaint through `CPedDecoration` (`heads`) /
    /// `PS_DecorationBlend`.
    pub const fn layers(self) -> &'static [FacepaintMaskLayer] {
        match self {
            Self::Off => &[],
            // Native 1024x1024 `heads` UV0 full-face foundation mask (`decorations_0_3.ttpf`,
            // BC7 Alpha): covers forehead, cheeks, nose, jaw, chin with exact UV0 eye/nostril/lip
            // openings (lip cutout strictly inside retail lipstick bounds) and soft hairline/jaw fade.
            Self::FullFaceLipSafe => &[FacepaintMaskLayer {
                mask_hash: 0x5420_5BFD_8BBB_99E8,
                mask_channel: FacepaintMaskChannel::Alpha,
                uv_transform: FACEPAINT_UV_IDENTITY,
                default_srgb: [250, 250, 250],
                custom_scale: 1.0,
            }],
            // Native 1024x1024 `heads` UV0 painterly/smeared full-face mask (`decorations_0_3.ttpf`,
            // BC7 Alpha): full face + ears + over-lips with organic painted texture and soft jaw fade.
            Self::FullFaceSmeared => &[FacepaintMaskLayer {
                mask_hash: 0x3270_AC16_B7F5_7364,
                mask_channel: FacepaintMaskChannel::Alpha,
                uv_transform: FACEPAINT_UV_IDENTITY,
                default_srgb: [250, 250, 250],
                custom_scale: 1.0,
            }],
            // Native 512x512 smooth feathered disc (`decorations_3_3.ttpf`, BC7 Alpha) fitted to
            // the exact `heads` UV0 face oval: 100% glass-smooth solid coverage over the entire
            // face including eyelids & lips (zero holes, soft hairline/jaw feather, zero neck seam).
            Self::FullFaceMask => &[FacepaintMaskLayer {
                mask_hash: 0x26EA_BBCC_EAD6_F953,
                mask_channel: FacepaintMaskChannel::Alpha,
                uv_transform: FACEPAINT_UV_SOLID_FACE_OVAL,
                default_srgb: [250, 250, 250],
                custom_scale: 1.0,
            }],
            Self::VStripe => &[FacepaintMaskLayer {
                mask_hash: 0xD4D8_4E81_9AA1_CE86,
                mask_channel: FacepaintMaskChannel::Red,
                uv_transform: FACEPAINT_UV0_TO_UV1,
                default_srgb: [244, 236, 236],
                custom_scale: 1.0,
            }],
            Self::WarPaint => &[FacepaintMaskLayer {
                mask_hash: 0x9D4C_1B97_011D_FC3B,
                mask_channel: FacepaintMaskChannel::Red,
                uv_transform: FACEPAINT_UV0_TO_UV1,
                default_srgb: [200, 176, 176],
                custom_scale: 1.0,
            }],
            Self::Tribal => &[FacepaintMaskLayer {
                mask_hash: 0x9E0D_74E3_0B33_5537,
                mask_channel: FacepaintMaskChannel::Red,
                uv_transform: FACEPAINT_UV0_TO_UV1,
                default_srgb: [244, 236, 236],
                custom_scale: 1.0,
            }],
            Self::EyeStripes => &[FacepaintMaskLayer {
                mask_hash: 0x4ECD_0195_178C_1E70,
                mask_channel: FacepaintMaskChannel::Red,
                uv_transform: FACEPAINT_UV0_TO_UV1,
                default_srgb: [244, 236, 236],
                custom_scale: 1.0,
            }],
            Self::NoseStripe => &[FacepaintMaskLayer {
                mask_hash: 0x8AAC_9197_0718_D304,
                mask_channel: FacepaintMaskChannel::Red,
                uv_transform: FACEPAINT_UV0_TO_UV1,
                default_srgb: [244, 236, 236],
                custom_scale: 1.0,
            }],
            Self::NoseZinc => &[FacepaintMaskLayer {
                mask_hash: 0x0DD8_B58F_AA28_45E0,
                mask_channel: FacepaintMaskChannel::Red,
                uv_transform: FACEPAINT_UV0_TO_UV1,
                default_srgb: [244, 236, 236],
                custom_scale: 1.0,
            }],
            Self::LowerFace => &[FacepaintMaskLayer {
                mask_hash: 0xE2D5_ED3D_A293_4104,
                mask_channel: FacepaintMaskChannel::Red,
                uv_transform: FACEPAINT_UV0_TO_UV1,
                default_srgb: [250, 250, 250],
                custom_scale: 1.0,
            }],
            Self::JawPaint => &[FacepaintMaskLayer {
                mask_hash: 0x9252_E94F_DB9F_FA38,
                mask_channel: FacepaintMaskChannel::Red,
                uv_transform: FACEPAINT_UV0_TO_UV1,
                default_srgb: [20, 20, 24],
                custom_scale: 1.0,
            }],
            Self::SootFullFace => &[
                FacepaintMaskLayer {
                    mask_hash: 0xF2B0_C361_B134_807D,
                    mask_channel: FacepaintMaskChannel::Red,
                    uv_transform: FACEPAINT_UV0_TO_UV1,
                    default_srgb: [24, 24, 26],
                    custom_scale: 1.0,
                },
                FacepaintMaskLayer {
                    mask_hash: 0x4D5D_7517_D897_A6B9,
                    mask_channel: FacepaintMaskChannel::Red,
                    uv_transform: FACEPAINT_UV0_TO_UV1,
                    default_srgb: [16, 16, 18],
                    custom_scale: 0.70,
                },
            ],
            Self::CamoFull => &[
                FacepaintMaskLayer {
                    mask_hash: 0x9536_CF2D_CD8D_7EED,
                    mask_channel: FacepaintMaskChannel::Red,
                    uv_transform: FACEPAINT_UV0_TO_UV1,
                    default_srgb: [44, 58, 40],
                    custom_scale: 1.0,
                },
                FacepaintMaskLayer {
                    mask_hash: 0x56A8_F6E4_555C_31BD,
                    mask_channel: FacepaintMaskChannel::Red,
                    uv_transform: FACEPAINT_UV0_TO_UV1,
                    default_srgb: [22, 28, 20],
                    custom_scale: 0.72,
                },
                FacepaintMaskLayer {
                    mask_hash: 0xD28A_3F95_BDC3_82B2,
                    mask_channel: FacepaintMaskChannel::Red,
                    uv_transform: FACEPAINT_UV0_TO_UV1,
                    default_srgb: [92, 68, 30],
                    custom_scale: 1.15,
                },
                FacepaintMaskLayer {
                    mask_hash: 0x9A15_C518_EBE7_B810,
                    mask_channel: FacepaintMaskChannel::Red,
                    uv_transform: FACEPAINT_UV0_TO_UV1,
                    default_srgb: [28, 40, 24],
                    custom_scale: 0.55,
                },
            ],
            Self::BloodSplatter => &[FacepaintMaskLayer {
                mask_hash: 0x76BA_2682_4AF7_F1CE,
                mask_channel: FacepaintMaskChannel::Red,
                uv_transform: FACEPAINT_UV0_TO_UV1,
                default_srgb: [140, 10, 14],
                custom_scale: 1.0,
            }],
            Self::MudPark => &[FacepaintMaskLayer {
                mask_hash: 0x8F1E_0EE6_B91E_F8C8,
                mask_channel: FacepaintMaskChannel::Red,
                uv_transform: FACEPAINT_UV0_TO_UV1,
                default_srgb: [74, 52, 34],
                custom_scale: 1.0,
            }],
        }
    }

    pub const fn preset_hash(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::FullFaceLipSafe => 0xCD4F_7E49,
            Self::FullFaceSmeared => 0xCD4F_7E49,
            Self::FullFaceMask => 0x245E_9F05,
            Self::VStripe => 0x8068_015D,
            Self::WarPaint => 0x73BD_E805,
            Self::Tribal => 0x5B96_B7B7,
            Self::EyeStripes => 0x9CD3_3A33,
            Self::NoseStripe => 0x903C_A102,
            Self::NoseZinc => 0x8612_8CAE,
            Self::LowerFace => 0x9AB7_991A,
            Self::JawPaint => 0x014A_D5E4,
            Self::SootFullFace => 0x062B_10EE,
            Self::CamoFull => 0xFD5E_07C6,
            Self::BloodSplatter => 0xE828_2AFE,
            Self::MudPark => 0x1034_938F,
        }
    }

    /// Optional auxiliary preset hash to stream during `StreamSkinOvBatch` (zone 1) without
    /// baking its grime layers into `BuildSkinOverlays` (zone 0), so its BC4 mask texture
    /// (`0xD209_F382_33AB_AB13`) stays resident in the Xbox title's global bindless texture store.
    pub const fn extra_stream_hash(self) -> Option<u32> {
        match self {
            Self::FullFaceLipSafe => Some(0x245E_9F05),
            _ => None,
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::FullFaceLipSafe => 1,
            Self::FullFaceSmeared => 2,
            Self::FullFaceMask => 3,
            Self::VStripe => 4,
            Self::WarPaint => 5,
            Self::Tribal => 6,
            Self::EyeStripes => 7,
            Self::NoseStripe => 8,
            Self::NoseZinc => 9,
            Self::LowerFace => 10,
            Self::JawPaint => 11,
            Self::SootFullFace => 12,
            Self::CamoFull => 13,
            Self::BloodSplatter => 14,
            Self::MudPark => 15,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::FullFaceLipSafe,
            2 => Self::FullFaceSmeared,
            3 => Self::FullFaceMask,
            4 => Self::VStripe,
            5 => Self::WarPaint,
            6 => Self::Tribal,
            7 => Self::EyeStripes,
            8 => Self::NoseStripe,
            9 => Self::NoseZinc,
            10 => Self::LowerFace,
            11 => Self::JawPaint,
            12 => Self::SootFullFace,
            13 => Self::CamoFull,
            14 => Self::BloodSplatter,
            15 => Self::MudPark,
            _ => Self::Off,
        }
    }
}

/// Live RGB tint override for the Xbox title Mode 8 opaque facepaint overlays, applied natively in
/// `PackMode8Overlays` (`0x00AD_19A0`) as `0xAA_BB_GG_RR` while preserving the Xbox title's packed opacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FacepaintColor {
    #[default]
    Default,
    White,
    Porcelain,
    JetBlack,
    Charcoal,
    CrimsonRed,
    BloodRed,
    HotPink,
    PastelPink,
    NeonOrange,
    Gold,
    Yellow,
    LimeGreen,
    Emerald,
    Teal,
    Cyan,
    RoyalBlue,
    NavyBlue,
    Purple,
    Magenta,
    Silver,
}

impl FacepaintColor {
    pub const ALL: [Self; 21] = [
        Self::Default,
        Self::White,
        Self::Porcelain,
        Self::JetBlack,
        Self::Charcoal,
        Self::CrimsonRed,
        Self::BloodRed,
        Self::HotPink,
        Self::PastelPink,
        Self::NeonOrange,
        Self::Gold,
        Self::Yellow,
        Self::LimeGreen,
        Self::Emerald,
        Self::Teal,
        Self::Cyan,
        Self::RoyalBlue,
        Self::NavyBlue,
        Self::Purple,
        Self::Magenta,
        Self::Silver,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Default (Preset)",
            Self::White => "Pure White",
            Self::Porcelain => "Porcelain / Pale",
            Self::JetBlack => "Jet Black",
            Self::Charcoal => "Charcoal",
            Self::CrimsonRed => "Crimson Red",
            Self::BloodRed => "Dark Blood Red",
            Self::HotPink => "Hot Pink",
            Self::PastelPink => "Pastel Pink",
            Self::NeonOrange => "Neon Orange",
            Self::Gold => "Gold",
            Self::Yellow => "Bright Yellow",
            Self::LimeGreen => "Lime Green",
            Self::Emerald => "Emerald Green",
            Self::Teal => "Teal",
            Self::Cyan => "Electric Cyan",
            Self::RoyalBlue => "Royal Blue",
            Self::NavyBlue => "Navy Blue",
            Self::Purple => "Deep Purple",
            Self::Magenta => "Magenta",
            Self::Silver => "Silver",
        }
    }

    /// Returns `Some([r, g, b])` override, or `None` to keep the native preset tint unchanged.
    pub const fn rgb(self) -> Option<[u8; 3]> {
        match self {
            Self::Default => None,
            Self::White => Some([250, 250, 250]),
            Self::Porcelain => Some([235, 224, 215]),
            Self::JetBlack => Some([16, 16, 18]),
            Self::Charcoal => Some([56, 58, 64]),
            Self::CrimsonRed => Some([200, 22, 32]),
            Self::BloodRed => Some([125, 14, 18]),
            Self::HotPink => Some([236, 48, 140]),
            Self::PastelPink => Some([242, 162, 198]),
            Self::NeonOrange => Some([245, 110, 20]),
            Self::Gold => Some([228, 178, 42]),
            Self::Yellow => Some([245, 224, 48]),
            Self::LimeGreen => Some([104, 224, 46]),
            Self::Emerald => Some([24, 152, 76]),
            Self::Teal => Some([28, 172, 160]),
            Self::Cyan => Some([36, 214, 240]),
            Self::RoyalBlue => Some([34, 92, 224]),
            Self::NavyBlue => Some([22, 42, 118]),
            Self::Purple => Some([128, 36, 196]),
            Self::Magenta => Some([196, 28, 168]),
            Self::Silver => Some([188, 194, 204]),
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Default => 0,
            Self::White => 1,
            Self::Porcelain => 2,
            Self::JetBlack => 3,
            Self::Charcoal => 4,
            Self::CrimsonRed => 5,
            Self::BloodRed => 6,
            Self::HotPink => 7,
            Self::PastelPink => 8,
            Self::NeonOrange => 9,
            Self::Gold => 10,
            Self::Yellow => 11,
            Self::LimeGreen => 12,
            Self::Emerald => 13,
            Self::Teal => 14,
            Self::Cyan => 15,
            Self::RoyalBlue => 16,
            Self::NavyBlue => 17,
            Self::Purple => 18,
            Self::Magenta => 19,
            Self::Silver => 20,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::White,
            2 => Self::Porcelain,
            3 => Self::JetBlack,
            4 => Self::Charcoal,
            5 => Self::CrimsonRed,
            6 => Self::BloodRed,
            7 => Self::HotPink,
            8 => Self::PastelPink,
            9 => Self::NeonOrange,
            10 => Self::Gold,
            11 => Self::Yellow,
            12 => Self::LimeGreen,
            13 => Self::Emerald,
            14 => Self::Teal,
            15 => Self::Cyan,
            16 => Self::RoyalBlue,
            17 => Self::NavyBlue,
            18 => Self::Purple,
            19 => Self::Magenta,
            20 => Self::Silver,
            _ => Self::Default,
        }
    }
}

/// Surface sheen / PBR roughness finish for native `CPedDecoration` facepaint (`const_extra[1]`
/// in `PS_DecorationBlend`: `R=0x00` dielectric, `G=roughness`, `B=0xFF` AO, `A=0xFF`), paired
/// with a smooth flat tangent-space normal (`const_extra[0] = 0x00FF_7F7F`) so facepaint never
/// looks floury or powdery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FacepaintFinish {
    /// Smooth creamy cosmetic gloss (default, roughness ~0.14).
    #[default]
    Glossy,
    /// High-shine wet lip-gloss / latex sheen (roughness ~0.04).
    WetGloss,
    /// Soft satin theatrical paint sheen (roughness ~0.35).
    Satin,
    /// Smooth matte cosmetic paint (roughness ~0.82, still zero flour grain).
    Matte,
}

impl FacepaintFinish {
    pub const ALL: [Self; 4] = [Self::Glossy, Self::WetGloss, Self::Satin, Self::Matte];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Glossy => "Glossy",
            Self::WetGloss => "Wet Gloss",
            Self::Satin => "Satin",
            Self::Matte => "Matte",
        }
    }

    /// Packed `const_extra[1]` RGBA8 (`0xAA_BB_GG_RR`) consumed by `PS_DecorationBlend` (`label_0F20`)
    /// when `flags & 0x0040_0000` is set: `R=0` (non-metal), `G=roughness`, `B=0xFF` (AO=1.0), `A=0xFF`.
    pub const fn const_extra_1(self) -> u32 {
        match self {
            Self::Glossy => 0xFF_FF_24_00,
            Self::WetGloss => 0xFF_FF_0A_00,
            Self::Satin => 0xFF_FF_5A_00,
            Self::Matte => 0xFF_FF_D2_00,
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Glossy => 0,
            Self::WetGloss => 1,
            Self::Satin => 2,
            Self::Matte => 3,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::WetGloss,
            2 => Self::Satin,
            3 => Self::Matte,
            _ => Self::Glossy,
        }
    }
}

/// Verified native the Xbox title retail `512x512 BC7_UNORM_SRGB` human iris albedo textures (`ped_standard_eye`),
/// visually audited from `ttdb_peds_0..3.ttpf` and swapped cleanly via `ResolvePieceAssets` (`0x142790680`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EyeColor {
    #[default]
    Default,
    DeepEspresso,
    DarkChestnut,
    WarmChocolate,
    MediumBrown,
    LightBrown,
    AmberHoney,
    Hazel,
    EmeraldGreen,
    AquaSeaGreen,
    SageGreyGreen,
    SlateGrey,
    IceBlue,
    OceanBlue,
}

impl EyeColor {
    pub const ALL: [Self; 14] = [
        Self::Default,
        Self::DeepEspresso,
        Self::DarkChestnut,
        Self::WarmChocolate,
        Self::MediumBrown,
        Self::LightBrown,
        Self::AmberHoney,
        Self::Hazel,
        Self::EmeraldGreen,
        Self::AquaSeaGreen,
        Self::SageGreyGreen,
        Self::SlateGrey,
        Self::IceBlue,
        Self::OceanBlue,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Default (Stock)",
            Self::DeepEspresso => "Deep Espresso",
            Self::DarkChestnut => "Dark Chestnut",
            Self::WarmChocolate => "Warm Chocolate",
            Self::MediumBrown => "Medium Brown",
            Self::LightBrown => "Light Brown",
            Self::AmberHoney => "Amber / Honey",
            Self::Hazel => "Hazel",
            Self::EmeraldGreen => "Emerald Green",
            Self::AquaSeaGreen => "Aqua / Sea Green",
            Self::SageGreyGreen => "Sage Grey-Green",
            Self::SlateGrey => "Slate Grey",
            Self::IceBlue => "Ice Blue",
            Self::OceanBlue => "Ocean Blue",
        }
    }

    /// Returns the verified retail `ttdb_peds_*.ttpf` 64-bit iris albedo hash, or `0` for Stock.
    pub const fn albedo_hash(self) -> u64 {
        match self {
            Self::Default => 0,
            Self::DeepEspresso => 0x8BD4_4F83_1A9C_0AF5,
            Self::DarkChestnut => 0x794F_6D1C_8C26_9F94,
            Self::WarmChocolate => 0x306F_BB5E_6201_2AF7,
            Self::MediumBrown => 0x047A_0CCD_9EC5_3D59,
            Self::LightBrown => 0x4294_53B7_A2EB_9980,
            Self::AmberHoney => 0xBEE1_8885_7A5F_BF11,
            Self::Hazel => 0x242B_967B_64E4_E425,
            Self::EmeraldGreen => 0xACFB_3BEC_EBE4_FFA9,
            Self::AquaSeaGreen => 0x39E2_3C8D_94A8_E2A1,
            Self::SageGreyGreen => 0x8328_E89D_3833_A52B,
            Self::SlateGrey => 0x1955_D5C1_BB8A_433B,
            Self::IceBlue => 0x84A8_90B1_C490_6038,
            Self::OceanBlue => 0xF484_0EF4_2714_D070,
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Default => 0,
            Self::DeepEspresso => 1,
            Self::DarkChestnut => 2,
            Self::WarmChocolate => 3,
            Self::MediumBrown => 4,
            Self::LightBrown => 5,
            Self::AmberHoney => 6,
            Self::Hazel => 7,
            Self::EmeraldGreen => 8,
            Self::AquaSeaGreen => 9,
            Self::SageGreyGreen => 10,
            Self::SlateGrey => 11,
            Self::IceBlue => 12,
            Self::OceanBlue => 13,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::DeepEspresso,
            2 => Self::DarkChestnut,
            3 => Self::WarmChocolate,
            4 => Self::MediumBrown,
            5 => Self::LightBrown,
            6 => Self::AmberHoney,
            7 => Self::Hazel,
            8 => Self::EmeraldGreen,
            9 => Self::AquaSeaGreen,
            10 => Self::SageGreyGreen,
            11 => Self::SlateGrey,
            12 => Self::IceBlue,
            13 => Self::OceanBlue,
            _ => Self::Default,
        }
    }
}

/// Verified native the Xbox title `head_skins.json` (`ttdb_peds_*.ttpf`) gender-matched `1024x1024` head skin
/// albedo + `512x1024` normal pairs across all 6 retail ethnicities (pixel-exact `heads` UV0 alignment).
/// the Xbox title's `ApplySkinTone` (`0x1407c6c60` -> `0x1407c7090`) reads `[tex + 0x20]` on the resolved head
/// albedo and automatically calibrates it to the ped's active `SLOT_SKINTONE` (`0x2B7F_9BC8`) with zero
/// neck seam.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadEthnicity {
    #[default]
    Default,
    African,
    EastAsian,
    Caucasian,
    HispanicLatino,
    MiddleEastern,
    SouthAsian,
}

impl HeadEthnicity {
    pub const ALL: [Self; 7] = [
        Self::Default,
        Self::African,
        Self::EastAsian,
        Self::Caucasian,
        Self::HispanicLatino,
        Self::MiddleEastern,
        Self::SouthAsian,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "Default (Stock)",
            Self::African => "African",
            Self::EastAsian => "East Asian",
            Self::Caucasian => "Caucasian",
            Self::HispanicLatino => "Hispanic / Latino",
            Self::MiddleEastern => "Middle Eastern",
            Self::SouthAsian => "South Asian",
        }
    }

    /// Returns `Some((albedo_hash, normal_hash))` for clean, visually verified gender-matched retail
    /// head skin textures (`fr1_*` for Female, `mr1_*` for Male), or `None` for Stock.
    pub const fn textures(self, is_male: bool) -> Option<(u64, u64)> {
        if is_male {
            match self {
                Self::Default => None,
                // mr1_afr_3_y (clean young African male, zero baked beard/spots)
                Self::African => Some((0x37EB_2DB4_3BA4_2DD8, 0xE8F4_7D63_E120_C1F0)),
                // mr1_asi_1_y (clean-shaven young East Asian male)
                Self::EastAsian => Some((0x3B56_D0C7_1F9D_1120, 0xBD01_CF30_A8D3_621F)),
                // mr1_cau_y (clean-shaven young Caucasian male)
                Self::Caucasian => Some((0x1043_9131_511E_5871, 0x03F5_3CF2_F9B3_C01E)),
                // mr1_lat_3_y (clean-shaven young Hispanic/Latino male)
                Self::HispanicLatino => Some((0x5061_0265_18F4_0C1C, 0x72D5_8286_4A70_8C01)),
                // mr1_mea_m (clean Middle Eastern male)
                Self::MiddleEastern => Some((0x810C_81B3_2FD8_7187, 0x72BE_2EEE_2578_0F1C)),
                // mr1_sas_1_m (clean warm South Asian male)
                Self::SouthAsian => Some((0xED51_2113_39BF_1216, 0x82B3_60ED_E2E3_57E7)),
            }
        } else {
            match self {
                Self::Default => None,
                // fr1_afr_y (clean young African female)
                Self::African => Some((0x4AED_B007_F2B1_CA3D, 0x7742_FFA7_E241_BD32)),
                // fr1_asi_y (clean young East Asian female)
                Self::EastAsian => Some((0xDDB7_5181_B9EF_9DFC, 0x1794_73E0_CE00_DEF0)),
                // fr1_cau_3_y (clean freckle-free young Caucasian female)
                Self::Caucasian => Some((0x1892_0204_FBDD_2191, 0x0BC6_94C7_8110_B1D7)),
                // fr1_lat_y (clean young Hispanic/Latina female)
                Self::HispanicLatino => Some((0x3DCB_B342_3840_4DD1, 0x9AB1_9831_F970_B772)),
                // fr1_mea_m (clean Middle Eastern female)
                Self::MiddleEastern => Some((0x7EEB_5CC7_4738_59E8, 0x8352_EE0F_9495_4254)),
                // fr1_sas_y (clean young South Asian female)
                Self::SouthAsian => Some((0x72A6_0281_3C6E_513E, 0xBCB2_0067_CAD0_02BC)),
            }
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Default => 0,
            Self::African => 1,
            Self::EastAsian => 2,
            Self::Caucasian => 3,
            Self::HispanicLatino => 4,
            Self::MiddleEastern => 5,
            Self::SouthAsian => 6,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::African,
            2 => Self::EastAsian,
            3 => Self::Caucasian,
            4 => Self::HispanicLatino,
            5 => Self::MiddleEastern,
            6 => Self::SouthAsian,
            _ => Self::Default,
        }
    }

    /// Verified native `SLOT_SKINTONE` (`0x2B7F_9BC8`) item hash that pairs naturally with each
    /// ethnicity (auto-selected when choosing an ethnicity so face + body match immediately with
    /// zero neck seam; player can still freely adjust any of the 123 Skin Tones afterward).
    pub const fn default_skin_tone_item(self) -> u32 {
        match self {
            Self::Default => 0,
            Self::African => 0xA5A8_3897,        // mel=0.431 blend=1.000 hemo=0.100 (deep rich brown)
            Self::EastAsian => 0x55A0_8B23,      // mel=0.110 blend=0.000 hemo=0.130 (light warm)
            Self::Caucasian => 0x244D_C378,      // mel=0.080 blend=0.000 hemo=0.130 (fair rosy)
            Self::HispanicLatino => 0x989C_4868, // mel=0.202 blend=0.264 hemo=0.100 (tan olive)
            Self::MiddleEastern => 0xCD9B_F9A9,  // mel=0.242 blend=0.264 hemo=0.100 (olive bronze)
            Self::SouthAsian => 0x10DB_4714,     // mel=0.312 blend=0.486 hemo=0.100 (warm bronze/brown)
        }
    }

    /// Neck-matched retail body skin shade (`SLOT_BODYUPPERS` + `SLOT_BODYLOWERS`) paired with
    /// each ethnicity (verified within `d = 1..4` sRGB of each ethnic head's neck edge).
    pub const fn default_body_skin_shade(self) -> Option<BodySkinShade> {
        match self {
            Self::Default => None,
            Self::African => Some(BodySkinShade::RichBrown),
            Self::EastAsian => Some(BodySkinShade::WarmGolden),
            Self::Caucasian => Some(BodySkinShade::Light),
            Self::HispanicLatino => Some(BodySkinShade::OliveMedium),
            Self::MiddleEastern => Some(BodySkinShade::OliveMedium),
            Self::SouthAsian => Some(BodySkinShade::OliveMedium),
        }
    }
}

/// Native the Xbox title retail body skin albedo tier (`SLOT_BODYUPPERS = 0x3817_131D` torso/arms/hands +
/// `SLOT_BODYLOWERS = 0x4492_5BFD` pelvis/legs/feet, `512x1024 BC7_UNORM_SRGB`).
///
/// `MatchEthnicity` (default) automatically selects the neck-matched body skin for the active
/// [`HeadEthnicity`] (or leaves stock untouched when `HeadEthnicity::Default`). Selecting any of
/// the 6 explicit tiers overrides the body skin independently while preserving original body normal
/// maps, tattoos, and skin overlays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodySkinShade {
    #[default]
    MatchEthnicity,
    PorcelainFair,
    Light,
    WarmGolden,
    OliveMedium,
    RichBrown,
    DeepEbony,
}

impl BodySkinShade {
    pub const ALL: [Self; 7] = [
        Self::MatchEthnicity,
        Self::PorcelainFair,
        Self::Light,
        Self::WarmGolden,
        Self::OliveMedium,
        Self::RichBrown,
        Self::DeepEbony,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::MatchEthnicity => "Match Ethnicity",
            Self::PorcelainFair => "Porcelain Fair",
            Self::Light => "Light",
            Self::WarmGolden => "Warm Golden",
            Self::OliveMedium => "Olive / Medium",
            Self::RichBrown => "Rich Brown",
            Self::DeepEbony => "Deep Ebony",
        }
    }

    /// Returns `Some((wardrobe_alias_hash, canonical_ttpf_hash))` for clean, gender-matched retail
    /// upper-body (`SLOT_BODYUPPERS`) skin albedo textures (`fr1` smooth female without baked male
    /// nipples, `mr1` clean young/mid male), or `None` for `MatchEthnicity`.
    pub const fn upper_albedo(self, is_male: bool) -> Option<(u64, u64)> {
        if is_male {
            match self {
                Self::MatchEthnicity => None,
                Self::PorcelainFair => Some((0x0004_0662_DAF8_3665, 0x8E98_C5FB_0689_057F)),
                Self::Light => Some((0x371C_B920_4FBA_243A, 0x0BEE_707E_0B75_23EF)),
                Self::WarmGolden => Some((0xE556_BF33_9DDD_2221, 0xB966_7B40_E0D3_54D3)),
                Self::OliveMedium => Some((0x2061_A740_C819_46D2, 0x73B0_ADCA_2DE5_8BEB)),
                Self::RichBrown => Some((0xDA27_41DA_BFC8_C76D, 0xFAC2_D727_2F69_8768)),
                Self::DeepEbony => Some((0x2A8C_B6BB_F72B_14E5, 0x9400_D0B4_D1BC_8F1B)),
            }
        } else {
            match self {
                Self::MatchEthnicity => None,
                Self::PorcelainFair => Some((0xEA09_699E_6BF9_66D8, 0x5E25_4997_3F2E_4663)),
                // Clean unpatched retail Light female skin (`RGB 181,138,125`, `ttdb_peds_0_3.ttpf`)
                // so Lucia & Vicky never collide with Mandy's `27d85c83d55837f1` (`Mandy-Areola-Patcher`).
                Self::Light => Some((0xD226_1FF5_75ED_0C50, 0xD226_1FF5_75ED_0C50)),
                Self::WarmGolden => Some((0xE142_8006_16F9_56B4, 0x09A5_7311_DDDE_C1FA)),
                Self::OliveMedium => Some((0xCB95_198F_8A74_CB70, 0x96F2_C7A5_94E9_A3E5)),
                Self::RichBrown => Some((0xD9B0_7C74_70E9_753D, 0xD130_1A55_92BF_22B6)),
                Self::DeepEbony => Some((0xD563_89DE_3FA0_27E5, 0x958E_810A_A52A_64B2)),
            }
        }
    }

    /// Returns `Some((wardrobe_alias_hash, canonical_ttpf_hash))` for clean, gender-matched retail
    /// lower-body (`SLOT_BODYLOWERS`) skin albedo textures, or `None` for `MatchEthnicity`.
    pub const fn lower_albedo(self, is_male: bool) -> Option<(u64, u64)> {
        if is_male {
            match self {
                Self::MatchEthnicity => None,
                Self::PorcelainFair => Some((0x4FE0_EE16_0BB4_0956, 0xB341_689E_AFCC_C45A)),
                Self::Light => Some((0xB5B1_7003_B6FD_F6CA, 0x149F_4A09_284A_AAA8)),
                Self::WarmGolden => Some((0xF84D_1B58_F8C4_4CC9, 0x337D_40A9_E3C8_7A70)),
                Self::OliveMedium => Some((0xD1A5_58C7_FA70_219A, 0xE9F8_57CA_3A44_37AA)),
                Self::RichBrown => Some((0x56AD_5C05_AB16_B81B, 0x7E4A_D11F_38C0_F381)),
                Self::DeepEbony => Some((0x5FC8_BFFD_8039_9189, 0xB713_EDAF_1DA4_1D7C)),
            }
        } else {
            match self {
                Self::MatchEthnicity => None,
                Self::PorcelainFair => Some((0x58BB_F89C_48A2_B1F6, 0xCCED_B4AE_4A2C_1A73)),
                Self::Light => Some((0x02C1_B093_0D8C_1F3F, 0x613A_8007_2ABE_54C4)),
                Self::WarmGolden => Some((0xC5C2_52F1_0374_46B3, 0x53DA_AD3C_B9E2_3528)),
                Self::OliveMedium => Some((0xF108_6533_87CD_FDDD, 0x06C4_F867_D482_A5BF)),
                Self::RichBrown => Some((0x41FC_F2D8_DB95_7998, 0xB5FF_6900_16FC_006B)),
                Self::DeepEbony => Some((0x89C9_F975_701C_0845, 0xAA2E_E03D_CE7B_9668)),
            }
        }
    }

    /// Returns `Some(albedo_hash)` for the dedicated retail male genitals (`SLOT_MALE_GENITALS =
    /// 0x2A7A_13A4`, `bodygenitalsgen_mr1_000_regular_ws00_full`) `512x512 BC1_SRGB` texture in
    /// `pack/core_restofworld/data/ttdb/peds/ttdb_peds.ttpf` (all 6 UV-correlation verified
    /// `0.97..=1.00` against Jason's stock `0xBCE4_D91D_A236_89C7`).
    pub const fn male_genitals_albedo(self) -> Option<u64> {
        match self {
            Self::MatchEthnicity => None,
            Self::PorcelainFair => Some(0xD275_9993_9E20_342F),
            Self::Light => Some(0xBCE4_D91D_A236_89C7),
            Self::WarmGolden => Some(0x270A_1487_560E_55CE),
            Self::OliveMedium => Some(0x0A5E_0AE4_E524_948B),
            Self::RichBrown => Some(0x3559_8434_4645_41B0),
            Self::DeepEbony => Some(0x4642_4E1F_6976_5C64),
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::MatchEthnicity => 0,
            Self::PorcelainFair => 1,
            Self::Light => 2,
            Self::WarmGolden => 3,
            Self::OliveMedium => 4,
            Self::RichBrown => 5,
            Self::DeepEbony => 6,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::PorcelainFair,
            2 => Self::Light,
            3 => Self::WarmGolden,
            4 => Self::OliveMedium,
            5 => Self::RichBrown,
            6 => Self::DeepEbony,
            _ => Self::MatchEthnicity,
        }
    }

    /// Matching retail `SLOT_SKINTONE` (`0x2B7F_9BC8`) item hash so Mode 4/5 overlays (areolae,
    /// genital tinting, tanlines) and SSS align with the chosen body skin shade.
    pub const fn default_skin_tone_item(self) -> u32 {
        match self {
            Self::MatchEthnicity => 0,
            Self::PorcelainFair => 0x244D_C378,
            Self::Light => 0x244D_C378,
            Self::WarmGolden => 0x55A0_8B23,
            Self::OliveMedium => 0x989C_4868,
            Self::RichBrown => 0xA5A8_3897,
            Self::DeepEbony => 0xA5A8_3897,
        }
    }
}

/// Native the Xbox title skin overlays (cellulite, stretchmarks, tanlines, body oil, facepaint), native ped sweat,
/// head ethnicity skin maps, iris eye colors, & 3D strand hair settings (pubic, armpit, eyebrows).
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
    /// Native the Xbox title 3D strand eyebrow color (`SLOT_BROWS = 0x7C50_AD43` via `ResolveStrandHair`).
    pub eyebrow_color: HairColorChoice,
    /// Native the Xbox title Skin Overlay Mode 7 glossy body oil film (`0.0..=1.0`, skin only).
    pub body_oil: f32,
    /// native in-game ped sweat & Mode 9 anatomical sweat sheen (`0.0..=1.0`).
    pub body_sweat: f32,
    /// Native the Xbox title `CPedDecoration` (`heads`) facepaint pattern (draws under all makeup).
    pub facepaint_style: FacepaintStyle,
    /// Live RGB tint override for native `CPedDecoration` facepaint (`RenderDecorationBlend`).
    pub facepaint_color: FacepaintColor,
    /// Native facepaint surface sheen (`Glossy` / `Wet Gloss` / `Satin` / `Matte`).
    pub facepaint_finish: FacepaintFinish,
    /// Native facepaint opacity (`0.0..=1.0`).
    pub facepaint_opacity: f32,
    /// Native the Xbox title `head_skins` ethnic head texture & normal override (`ResolvePieceAssets`).
    pub head_ethnicity: HeadEthnicity,
    /// Native the Xbox title `SLOT_BODYUPPERS` + `SLOT_BODYLOWERS` body skin albedo tier override.
    pub body_skin_shade: BodySkinShade,
    /// Native the Xbox title `ped_standard_eye` iris albedo override (`ResolvePieceAssets`).
    pub eye_color: EyeColor,
}

impl BodyDetails {
    /// Resolves the active body skin shade: explicit override if chosen, otherwise the neck-matched
    /// shade of `head_ethnicity` (or `None` when both are stock/default).
    #[inline]
    pub const fn effective_body_skin_shade(&self) -> Option<BodySkinShade> {
        match self.body_skin_shade {
            BodySkinShade::MatchEthnicity => self.head_ethnicity.default_body_skin_shade(),
            explicit => Some(explicit),
        }
    }

    #[inline]
    pub fn is_default(&self) -> bool {
        self.cellulite < 0.005
            && (matches!(self.stretchmarks_style, StretchmarksStyle::Off) || self.stretchmarks < 0.005)
            && (matches!(self.tanlines_style, TanlinesStyle::Off) || self.tanlines < 0.005)
            && matches!(self.pubic_hair_style, PubicHairStyle::Default)
            && matches!(self.pubic_hair_color, HairColorChoice::MatchHead)
            && matches!(self.armpit_hair_style, ArmpitHairStyle::Default)
            && matches!(self.armpit_hair_color, HairColorChoice::MatchHead)
            && matches!(self.eyebrow_color, HairColorChoice::MatchHead)
            && self.body_oil < 0.005
            && self.body_sweat < 0.005
            && (matches!(self.facepaint_style, FacepaintStyle::Off) || self.facepaint_opacity < 0.005)
            && matches!(self.head_ethnicity, HeadEthnicity::Default)
            && matches!(self.body_skin_shade, BodySkinShade::MatchEthnicity)
            && matches!(self.eye_color, EyeColor::Default)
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
        let brow_col = self.eyebrow_color.to_u8() as u64;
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
            | ((brow_col & 0x1F) << 57)
    }

    /// Packs `facepaint_style` (bits 0..=7), `facepaint_opacity` `0..=100` (bits 8..=15),
    /// `facepaint_color` (bits 16..=23), and `facepaint_finish` (bits 24..=27) into a lock-free
    /// `u32` (returns `0` when facepaint is Off or opacity is 0%).
    #[inline]
    pub fn pack_facepaint_u32(&self) -> u32 {
        let style = self.facepaint_style.to_u8() as u32;
        let op = (self.facepaint_opacity.clamp(0.0, 1.0) * 100.0).round() as u32;
        let col = self.facepaint_color.to_u8() as u32;
        let fin = self.facepaint_finish.to_u8() as u32;
        if style == 0 || op == 0 {
            0
        } else {
            (style & 0xFF)
                | ((op.min(100) & 0xFF) << 8)
                | ((col & 0xFF) << 16)
                | ((fin & 0x0F) << 24)
        }
    }

    /// Packs `eye_color` (bits 0..=7), `head_ethnicity` (bits 8..=15), and `body_skin_shade`
    /// (bits 16..=23) into a lock-free `u32` (`0` when all three are Default/Stock).
    #[inline]
    pub fn pack_appearance_u32(&self) -> u32 {
        (self.eye_color.to_u8() as u32)
            | ((self.head_ethnicity.to_u8() as u32) << 8)
            | ((self.body_skin_shade.to_u8() as u32) << 16)
    }

    pub fn unpack_u64(bits: u64) -> Self {
        Self::unpack_all(bits, 0, 0)
    }

    pub fn unpack_parts(bits: u64, fp_bits: u32) -> Self {
        Self::unpack_all(bits, fp_bits, 0)
    }

    pub fn unpack_all(bits: u64, fp_bits: u32, app_bits: u32) -> Self {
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
        let brow_col = HairColorChoice::from_u8(((bits >> 57) & 0x1F) as u8);
        let fp_style = FacepaintStyle::from_u8((fp_bits & 0xFF) as u8);
        let fp_op = ((fp_bits >> 8) & 0xFF).min(100) as f32 / 100.0;
        let fp_col = FacepaintColor::from_u8(((fp_bits >> 16) & 0xFF) as u8);
        let fp_fin = FacepaintFinish::from_u8(((fp_bits >> 24) & 0x0F) as u8);
        let eye_color = EyeColor::from_u8((app_bits & 0xFF) as u8);
        let head_ethnicity = HeadEthnicity::from_u8(((app_bits >> 8) & 0xFF) as u8);
        let body_skin_shade = BodySkinShade::from_u8(((app_bits >> 16) & 0xFF) as u8);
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
            eyebrow_color: brow_col,
            body_oil: oil_pct,
            body_sweat: sweat_pct,
            facepaint_style: fp_style,
            facepaint_color: fp_col,
            facepaint_finish: fp_fin,
            facepaint_opacity: fp_op,
            head_ethnicity,
            body_skin_shade,
            eye_color,
        }
    }

    /// Signature of GPU skin overlays & head decorations requiring a ped composer rebuild
    /// (Cellulite, Stretchmarks, Tanlines, Mode 7 Body Oil, and native `CPedDecoration` Facepaint).
    /// `body_sweat` is intentionally excluded because it updates live every frame with zero reload.
    #[inline]
    pub fn skin_overlay_sig(&self) -> u64 {
        let bits = self.pack_u64();
        let fp = self.pack_facepaint_u32() as u64;
        (bits & 0x07FF_FFFF) | (((bits >> 43) & 0x7F) << 27) | ((fp & 0x0FFF_FFFF) << 34)
    }

    #[inline]
    pub fn body_hair_sig(&self) -> u32 {
        let bits = self.pack_u64();
        (((bits >> 27) & 0xFFFF) as u32) | ((((bits >> 57) & 0x1F) as u32) << 16)
    }

    /// Signature of head/eye piece asset overrides (`HeadEthnicity` + `EyeColor`) requiring a
    /// head/eye piece re-submit so `ComposeVariation` -> `ResolvePieceAssets` re-runs live.
    #[inline]
    pub fn appearance_sig(&self) -> u32 {
        self.pack_appearance_u32()
    }
}

/// Curated native 3D lip geometry presets driven via the Xbox title's GPU neural facial deformer
/// (`FACIAL_TRANSLATION` `0x364D_3BDB` controls evaluated in `0x0495_3530`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LipShapePreset {
    #[default]
    Natural,
    FullPlump,
    PoutyDoll,
    CupidsBow,
    WideFull,
    HeartShaped,
    SubtleThin,
    HeavyFiller,
}

impl LipShapePreset {
    pub const ALL: [Self; 8] = [
        Self::Natural,
        Self::FullPlump,
        Self::PoutyDoll,
        Self::CupidsBow,
        Self::WideFull,
        Self::HeartShaped,
        Self::SubtleThin,
        Self::HeavyFiller,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Natural => "Natural (Stock)",
            Self::FullPlump => "Full & Plump",
            Self::PoutyDoll => "Pouty / Doll",
            Self::CupidsBow => "Cupid's Bow",
            Self::WideFull => "Wide & Full",
            Self::HeartShaped => "Heart-Shaped",
            Self::SubtleThin => "Subtle / Thin",
            Self::HeavyFiller => "Heavy Filler",
        }
    }

    /// Returns `(fullness, upper_lip, lower_lip, width, corners)` values for this preset.
    pub const fn values(self, is_male: bool) -> (f32, f32, f32, f32, f32) {
        if is_male {
            match self {
                Self::Natural => (0.0, 0.0, 0.0, 0.0, 0.0),
                Self::FullPlump => (0.45, 0.30, 0.45, 0.10, 0.0),
                Self::PoutyDoll => (0.35, 0.35, 0.40, -0.15, 0.05),
                Self::CupidsBow => (0.25, 0.45, 0.15, 0.0, 0.10),
                Self::WideFull => (0.30, 0.20, 0.30, 0.55, 0.10),
                Self::HeartShaped => (0.30, 0.35, 0.35, -0.25, 0.15),
                Self::SubtleThin => (-0.50, -0.35, -0.35, 0.15, 0.0),
                Self::HeavyFiller => (0.75, 0.60, 0.70, 0.05, 0.0),
            }
        } else {
            match self {
                Self::Natural => (0.0, 0.0, 0.0, 0.0, 0.0),
                Self::FullPlump => (0.65, 0.45, 0.65, 0.10, 0.10),
                Self::PoutyDoll => (0.75, 0.60, 0.80, -0.25, 0.15),
                Self::CupidsBow => (0.45, 0.75, 0.35, 0.05, 0.20),
                Self::WideFull => (0.50, 0.35, 0.45, 0.70, 0.20),
                Self::HeartShaped => (0.60, 0.65, 0.55, -0.35, 0.25),
                Self::SubtleThin => (-0.60, -0.45, -0.45, 0.15, 0.0),
                Self::HeavyFiller => (1.00, 0.90, 1.00, -0.05, 0.10),
            }
        }
    }
}

/// Real-time 3D lip geometry sculpting driven natively through the Xbox title's GPU neural facial deformer
/// (`FACIAL_TRANSLATION` controls). All sliders default to `0.0` (100% stock vanilla lips).
#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LipSculpt {
    pub preset: LipShapePreset,
    /// Overall lip fullness / eversion (`-1.0` thin/tucked .. `+1.2` plump/filler).
    pub fullness: f32,
    /// Upper lip height & projection (`-1.0` .. `+1.2`).
    pub upper_lip: f32,
    /// Lower lip fullness & drop (`-1.0` .. `+1.2`).
    pub lower_lip: f32,
    /// Mouth / lip horizontal width (`-1.0` narrow/pucker .. `+1.0` wide).
    pub width: f32,
    /// Mouth corner lift / downturn (`-1.0` .. `+1.0`).
    pub corners: f32,
}

impl LipSculpt {
    #[inline]
    pub fn is_neutral(&self) -> bool {
        self.fullness.abs() < 0.005
            && self.upper_lip.abs() < 0.005
            && self.lower_lip.abs() < 0.005
            && self.width.abs() < 0.005
            && self.corners.abs() < 0.005
    }

    pub fn apply_preset(&mut self, preset: LipShapePreset, is_male: bool) {
        self.preset = preset;
        let (f, u, l, w, c) = preset.values(is_male);
        self.fullness = f;
        self.upper_lip = u;
        self.lower_lip = l;
        self.width = w;
        self.corners = c;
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
    /// Native skin overlays (cellulite, stretchmarks, tanlines) & 3D pubic/armpit/eyebrow hair settings.
    #[serde(default)]
    pub details: BodyDetails,
    /// Native 3D lip geometry sculpting (the Xbox title GPU neural facial deformer).
    #[serde(default)]
    pub lips: LipSculpt,
    /// Optional saved grooming look (`"0x<slot>" -> "0x<item>:0x<variant>"`) captured when saving
    /// a custom preset inside Body Studio.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub grooming: BTreeMap<String, String>,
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
            lips: LipSculpt::default(),
            grooming: BTreeMap::new(),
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

    /// True if this preset has any non-default face/head settings (facepaint, eyebrow color,
    /// head ethnicity, eye color, 3D lip sculpt, or saved grooming).
    pub fn has_any_face_data(&self) -> bool {
        (!matches!(self.details.facepaint_style, FacepaintStyle::Off)
            && self.details.facepaint_opacity >= 0.005)
            || !matches!(self.details.eyebrow_color, HairColorChoice::MatchHead)
            || !matches!(self.details.head_ethnicity, HeadEthnicity::Default)
            || !matches!(self.details.body_skin_shade, BodySkinShade::MatchEthnicity)
            || !matches!(self.details.eye_color, EyeColor::Default)
            || !self.lips.is_neutral()
            || !self.grooming.is_empty()
    }

    /// Copies ONLY body fields (name, author, description, morphs, bones, normal tier, uncapped,
    /// and body-only skin/hair details) from `src`, leaving all face settings (facepaint,
    /// eyebrow color, 3D lip sculpt, and grooming) 100% untouched.
    pub fn apply_body_only_from(&mut self, src: &BodyPreset) {
        self.name = src.name.clone();
        self.author = src.author.clone();
        self.description = src.description.clone();
        self.uncapped = src.uncapped;
        self.normal_tier = src.normal_tier;
        self.skin_wetness = src.skin_wetness;
        self.normal_strength = src.normal_strength;
        self.custom_skin_normal = src.custom_skin_normal.clone();
        self.cbbe_sliders = src.cbbe_sliders.clone();
        self.morphs = src.morphs.clone();
        self.bones = src.bones;
        self.details.cellulite = src.details.cellulite;
        self.details.stretchmarks_style = src.details.stretchmarks_style;
        self.details.stretchmarks = src.details.stretchmarks;
        self.details.tanlines_style = src.details.tanlines_style;
        self.details.tanlines = src.details.tanlines;
        self.details.pubic_hair_style = src.details.pubic_hair_style;
        self.details.pubic_hair_color = src.details.pubic_hair_color;
        self.details.armpit_hair_style = src.details.armpit_hair_style;
        self.details.armpit_hair_color = src.details.armpit_hair_color;
        self.details.body_oil = src.details.body_oil;
        self.details.body_sweat = src.details.body_sweat;
    }

    /// Resets ONLY body fields to neutral Vanilla Stock while preserving all face settings
    /// (facepaint, eyebrow color, 3D lip sculpt, and grooming).
    pub fn clear_body_to_stock(&mut self) {
        let stock = Self::stock("Vanilla Stock", self.gender);
        self.apply_body_only_from(&stock);
    }

    /// Copies ONLY face fields (facepaint, eyebrow color, head ethnicity, eye color, 3D lip sculpt,
    /// and grooming) from an independent [`FacePreset`], leaving all body fields 100% untouched.
    pub fn apply_face_from(&mut self, face: &FacePreset) {
        self.details.facepaint_style = face.facepaint_style;
        self.details.facepaint_color = face.facepaint_color;
        self.details.facepaint_finish = face.facepaint_finish;
        self.details.facepaint_opacity = face.facepaint_opacity;
        self.details.eyebrow_color = face.eyebrow_color;
        self.details.head_ethnicity = face.head_ethnicity;
        self.details.body_skin_shade = face.body_skin_shade;
        self.details.eye_color = face.eye_color;
        self.lips = face.lips;
        self.grooming = face.grooming.clone();
    }

    /// Clears ONLY face fields to stock defaults while preserving all body fields.
    pub fn clear_face_to_stock(&mut self) {
        self.details.facepaint_style = FacepaintStyle::Off;
        self.details.facepaint_color = FacepaintColor::Default;
        self.details.facepaint_finish = FacepaintFinish::Glossy;
        self.details.facepaint_opacity = 0.0;
        self.details.eyebrow_color = HairColorChoice::MatchHead;
        self.details.head_ethnicity = HeadEthnicity::Default;
        self.details.body_skin_shade = BodySkinShade::MatchEthnicity;
        self.details.eye_color = EyeColor::Default;
        self.lips = LipSculpt::default();
        self.grooming.clear();
    }

    /// True if this preset has zero morph overrides, neutral bones/lips, default details, and `Auto` normals.
    pub fn is_vanilla_passthrough(&self) -> bool {
        self.morphs.is_empty()
            && self.bones.is_neutral()
            && self.lips.is_neutral()
            && self.details.is_default()
            && self.grooming.is_empty()
            && matches!(self.normal_tier, NormalTier::Auto)
    }

    /// True if ONLY the body portion of this preset is neutral Vanilla Stock (ignoring face fields).
    pub fn is_body_vanilla_passthrough(&self) -> bool {
        let mut copy = self.clone();
        copy.clear_face_to_stock();
        copy.is_vanilla_passthrough()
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

/// Independent face & head-look preset stored as `mods/body_studio/face_presets/<slug>.json`.
/// Strictly decoupled from [`BodyPreset`] so switching body shapes never wipes your face look,
/// and switching face presets never alters your body morphs or proportions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FacePreset {
    pub schema_version: u32,
    pub name: String,
    pub author: String,
    pub gender: BodyGender,
    pub description: String,
    /// Native the Xbox title `CPedDecoration` (`heads`, `grp = 2`) facepaint pattern.
    pub facepaint_style: FacepaintStyle,
    /// Live RGB tint override for facepaint.
    pub facepaint_color: FacepaintColor,
    /// Facepaint PBR sheen finish (`Glossy` / `WetGloss` / `Satin` / `Matte`).
    pub facepaint_finish: FacepaintFinish,
    /// Facepaint opacity (`0.0..=1.0`).
    pub facepaint_opacity: f32,
    /// Native 3D strand eyebrow color (`SLOT_BROWS`).
    pub eyebrow_color: HairColorChoice,
    /// Native `head_skins` ethnic head texture & normal override.
    pub head_ethnicity: HeadEthnicity,
    /// Native `SLOT_BODYUPPERS` + `SLOT_BODYLOWERS` body skin albedo shade override.
    pub body_skin_shade: BodySkinShade,
    /// Native `ped_standard_eye` iris albedo color override.
    pub eye_color: EyeColor,
    /// Native 3D lip geometry sculpting.
    pub lips: LipSculpt,
    /// Saved head/face grooming pieces (`"0x<slot>" -> "0x<item>:0x<variant>"`): hair, hair color,
    /// facial hair, skin tone, makeup layers, brows, lashes, nails, earrings, face/ear piercings,
    /// grills, and head tattoos.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub grooming: BTreeMap<String, String>,
}

impl Default for FacePreset {
    fn default() -> Self {
        Self::stock("Default Face", BodyGender::Universal)
    }
}

impl FacePreset {
    pub fn stock(name: impl Into<String>, gender: BodyGender) -> Self {
        Self {
            schema_version: 1,
            name: name.into(),
            author: "VI Body Studio".into(),
            gender,
            description: "Custom face & head look preset.".into(),
            facepaint_style: FacepaintStyle::Off,
            facepaint_color: FacepaintColor::Default,
            facepaint_finish: FacepaintFinish::Glossy,
            facepaint_opacity: 0.0,
            eyebrow_color: HairColorChoice::MatchHead,
            head_ethnicity: HeadEthnicity::Default,
            body_skin_shade: BodySkinShade::MatchEthnicity,
            eye_color: EyeColor::Default,
            lips: LipSculpt::default(),
            grooming: BTreeMap::new(),
        }
    }

    /// Captures all face/head fields from a live `BodyPreset` draft + optional captured grooming map.
    pub fn from_draft(
        name: impl Into<String>,
        slot: CharacterSlot,
        draft: &BodyPreset,
        grooming: BTreeMap<String, String>,
    ) -> Self {
        let gender = if slot.is_male() {
            BodyGender::Male
        } else {
            BodyGender::Female
        };
        Self {
            schema_version: 1,
            name: name.into(),
            author: "Custom (In-Game)".into(),
            gender,
            description: format!("Custom face preset created in-game for {}.", slot.display_name()),
            facepaint_style: draft.details.facepaint_style,
            facepaint_color: draft.details.facepaint_color,
            facepaint_finish: draft.details.facepaint_finish,
            facepaint_opacity: draft.details.facepaint_opacity,
            eyebrow_color: draft.details.eyebrow_color,
            head_ethnicity: draft.details.head_ethnicity,
            body_skin_shade: draft.details.body_skin_shade,
            eye_color: draft.details.eye_color,
            lips: draft.lips,
            grooming,
        }
    }

    pub fn is_neutral(&self) -> bool {
        (matches!(self.facepaint_style, FacepaintStyle::Off) || self.facepaint_opacity < 0.005)
            && matches!(self.eyebrow_color, HairColorChoice::MatchHead)
            && matches!(self.head_ethnicity, HeadEthnicity::Default)
            && matches!(self.body_skin_shade, BodySkinShade::MatchEthnicity)
            && matches!(self.eye_color, EyeColor::Default)
            && self.lips.is_neutral()
            && self.grooming.is_empty()
    }

    #[inline]
    pub fn is_compatible_with_gender(&self, is_male: bool) -> bool {
        match self.gender {
            BodyGender::Female => !is_male,
            BodyGender::Male => is_male,
            BodyGender::Universal => true,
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
    /// Character ID (`mandy`, `vicky`, `lucia`, `jason`) -> body preset slug (file stem without `.json`, or `""` for stock).
    pub characters: BTreeMap<String, String>,
    /// Independent per-character auto-load Face Preset slug (`mods/body_studio/face_presets/<slug>.json`, or `""` for none).
    #[serde(default)]
    pub face_presets: BTreeMap<String, String>,
}

impl Default for CharacterAssignments {
    fn default() -> Self {
        let mut characters = BTreeMap::new();
        let mut face_presets = BTreeMap::new();
        for c in CharacterSlot::ALL {
            characters.insert(c.id().to_owned(), String::new());
            face_presets.insert(c.id().to_owned(), String::new());
        }
        Self {
            schema_version: 1,
            enabled: true,
            apply_to_npcs: true,
            revision: 1,
            characters,
            face_presets,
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

    pub fn face_preset_for(&self, slot: CharacterSlot) -> &str {
        self.face_presets
            .get(slot.id())
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn set_face_preset(&mut self, slot: CharacterSlot, slug: impl Into<String>) {
        self.face_presets.insert(slot.id().to_owned(), slug.into());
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

    // 13. Jason Steroid Bodybuilder (Lv5 — Male-proportioned mr1 counterpart + 0x9FA193C9 vascular male normals)
    {
        let mut p = BodyPreset::stock("Jason Steroid Bodybuilder (Lv5)", BodyGender::Male);
        p.author = "VI Body Studio (Male mr1 Lv5 Steroid)".into();
        p.description = "Male-proportioned Level 5 Steroid Bodybuilder physique for Jason (mr1): massive vascular pecs, wide delts & lats, thick traps/arms, razor-cut six-pack abs & striated quads using Rockstar's native 0x9fa193c9 male bodybuilder normal maps.".into();
        p.uncapped = true;
        p.normal_tier = NormalTier::Bodybuilder;
        p.set_morph("gcmusclechest", 1.55);
        p.set_morph("gcweightchest", 0.45);
        p.set_morph("gcchestheight", 0.20);
        p.set_morph("gcmuscleshoulder", 1.50);
        p.set_morph("gcweightshoulder", 0.70);
        p.set_morph("gcmuscleback", 1.55);
        p.set_morph("gcweightback", 0.40);
        p.set_morph("gcmuscleneck", 1.25);
        p.set_morph("gcweightneck", 0.35);
        p.set_morph("gcmuscleupperarm", 1.55);
        p.set_morph("gcweightupperarm", 0.40);
        p.set_morph("gcmusclebiceps", 1.65);
        p.set_morph("gcmuscletriceps", 1.50);
        p.set_morph("gcmuscleforearm", 1.35);
        p.set_morph("gcweightforearm", 0.35);
        p.set_morph("gcmusclebelly", 1.35);
        p.set_morph("gcmusclemuffin", 1.25);
        p.set_morph("gcweightbelly", -0.35);
        p.set_morph("gcweightmuffin", -0.45);
        p.set_morph("gcmusclebutt", 1.15);
        p.set_morph("gcweightbutt", 0.15);
        p.set_morph("gcmusclehip", 1.00);
        p.set_morph("gchipwidth", 0.20);
        p.set_morph("gcmusclethigh", 1.55);
        p.set_morph("gcweightthigh", 0.50);
        p.set_morph("gcmusclecalf", 1.35);
        p.set_morph("gcweightcalf", 0.30);
        p.bones.thigh_bone_scale = 1.05;
        p.bones.calf_bone_scale = 1.04;
        out.push(("jason_steroid_bodybuilder_lv5".into(), p));
    }

    // 14. NPC: Manny Muscles (Exact retail cs_manny_muscles / cs_big_mike / cs_theimmigrator mr1 preset e23f1bf0)
    {
        let mut p = BodyPreset::stock("NPC: Manny Muscles (Jacked)", BodyGender::Male);
        p.author = "Rockstar the Xbox title (cs_manny_muscles)".into();
        p.description = "Exact retail body shape of Manny Muscles (cs_manny_muscles / cs_big_mike, preset 0xe23f1bf0): maxed 1.0 across all 12 male muscle groups + vascular Lv5 male normal maps.".into();
        p.normal_tier = NormalTier::Bodybuilder;
        p.set_morph("gcmuscleback", 1.00);
        p.set_morph("gcmusclebelly", 1.00);
        p.set_morph("gcmusclebutt", 1.00);
        p.set_morph("gcmusclecalf", 1.00);
        p.set_morph("gcmusclechest", 1.00);
        p.set_morph("gcmuscleforearm", 1.00);
        p.set_morph("gcmusclehip", 1.00);
        p.set_morph("gcmusclemuffin", 1.00);
        p.set_morph("gcmuscleneck", 1.00);
        p.set_morph("gcmuscleshoulder", 1.00);
        p.set_morph("gcmusclethigh", 1.00);
        p.set_morph("gcmuscleupperarm", 1.00);
        p.set_morph("gcmusclebiceps", 1.00);
        p.set_morph("gcmuscletriceps", 0.85);
        out.push(("jason_npc_manny_muscles".into(), p));
    }

    // 15. NPC: Mr. Mangrove / Bush (Exact retail cs_mister_mangrove / cs_bush heavyweight jacked mr1 preset 75df4852)
    {
        let mut p = BodyPreset::stock("NPC: Mr. Mangrove / Bush (Giant)", BodyGender::Male);
        p.author = "Rockstar the Xbox title (cs_mister_mangrove / cs_bush)".into();
        p.description = "Exact retail body shape of Mr. Mangrove & Bush (shape 0x75df4852): massive heavyweight jacked frame (M=+12.2, W=+3.6) + bulky Lv4 male powerlifter normal maps.".into();
        p.normal_tier = NormalTier::Ripped;
        p.set_morph("gcmuscleneck", 1.00);
        p.set_morph("gcmuscleshoulder", 1.00);
        p.set_morph("gcmuscleupperarm", 1.00);
        p.set_morph("gcmusclebiceps", 1.00);
        p.set_morph("gcmusclechest", 0.80);
        p.set_morph("gcmuscleback", 1.00);
        p.set_morph("gcmusclebelly", 0.80);
        p.set_morph("gcmusclemuffin", 1.00);
        p.set_morph("gcmusclehip", 1.00);
        p.set_morph("gcmusclebutt", 1.00);
        p.set_morph("gcmusclethigh", 1.00);
        p.set_morph("gcmusclecalf", 1.00);
        p.set_morph("gcmuscleforearm", 0.60);
        p.set_morph("gcweightchest", 0.40);
        p.set_morph("gcweightback", 0.50);
        p.set_morph("gcweightneck", 0.20);
        p.set_morph("gcweightupperarm", 0.40);
        p.set_morph("gcweightforearm", 0.80);
        p.set_morph("gcweightbelly", 0.30);
        p.set_morph("gcweightmuffin", 0.30);
        p.set_morph("gcweighthip", 0.50);
        p.set_morph("gcweightcalf", 0.20);
        p.set_morph("gchipheight", 0.40);
        p.set_morph("gcbutt", 0.50);
        out.push(("jason_npc_mister_mangrove".into(), p));
    }

    // 16. NPC: Bones (Exact retail cs_bones ultra-shredded low-bodyfat mr1 vector)
    {
        let mut p = BodyPreset::stock("NPC: Bones (Shredded Cut)", BodyGender::Male);
        p.author = "Rockstar the Xbox title (cs_bones)".into();
        p.description = "Exact retail body shape of Bones (cs_bones): ultra-lean low-bodyfat cut musculature (M=+11.4, W=-3.7) with vascular Lv5 male normal maps.".into();
        p.normal_tier = NormalTier::Bodybuilder;
        p.set_morph("gcmusclechest", 1.00);
        p.set_morph("gcmuscleback", 1.00);
        p.set_morph("gcmusclebelly", 1.00);
        p.set_morph("gcmusclethigh", 1.00);
        p.set_morph("gcmusclehip", 1.00);
        p.set_morph("gcmuscleshoulder", 0.80);
        p.set_morph("gcmuscleupperarm", 0.80);
        p.set_morph("gcmusclebiceps", 0.80);
        p.set_morph("gcmuscletriceps", 0.80);
        p.set_morph("gcmuscleforearm", 0.80);
        p.set_morph("gcmusclemuffin", 0.80);
        p.set_morph("gcmusclecalf", 0.80);
        p.set_morph("gcmuscleneck", 0.40);
        p.set_morph("gcmusclebutt", 0.40);
        p.set_morph("gcchestheight", 0.80);
        p.set_morph("gchipheight", 0.40);
        p.set_morph("gcweightneck", -0.40);
        p.set_morph("gcweightshoulder", -0.50);
        p.set_morph("gcweightupperarm", -0.50);
        p.set_morph("gcweightforearm", -0.30);
        p.set_morph("gcweightchest", -0.10);
        p.set_morph("gcweightback", -0.40);
        p.set_morph("gcweightbelly", 0.20);
        p.set_morph("gcweightmuffin", -0.10);
        p.set_morph("gcweightbutt", -0.60);
        p.set_morph("gcweightthigh", -0.40);
        p.set_morph("gcweightcalf", -0.60);
        out.push(("jason_npc_bones_shredded".into(), p));
    }

    // 17. NPC: Bledar / Erjon (Exact retail cs_bledar / cs_erjon lean fighter mr1 vector)
    {
        let mut p = BodyPreset::stock("NPC: Bledar / Erjon (Fighter)", BodyGender::Male);
        p.author = "Rockstar the Xbox title (cs_bledar / cs_erjon)".into();
        p.description = "Exact retail body shape of Bledar & Erjon (cs_bledar / cs_erjon): tight waist, high-muscle fighter build (M=+11.2, W=-3.4).".into();
        p.normal_tier = NormalTier::SixPackAbs;
        p.set_morph("gcmuscleback", 0.90);
        p.set_morph("gcmusclebelly", 0.90);
        p.set_morph("gcmusclebutt", 0.90);
        p.set_morph("gcmusclecalf", 0.90);
        p.set_morph("gcmuscleforearm", 0.90);
        p.set_morph("gcmusclehip", 0.90);
        p.set_morph("gcmusclemuffin", 0.90);
        p.set_morph("gcmuscleshoulder", 0.90);
        p.set_morph("gcmusclethigh", 0.90);
        p.set_morph("gcmuscleupperarm", 0.90);
        p.set_morph("gcmusclechest", 0.80);
        p.set_morph("gcmuscleneck", 0.60);
        p.set_morph("gcmusclebiceps", 0.40);
        p.set_morph("gcmuscletriceps", 0.40);
        p.set_morph("gcweightback", -0.10);
        p.set_morph("gcweightchest", -0.10);
        p.set_morph("gcweightforearm", -0.10);
        p.set_morph("gcweightneck", -0.10);
        p.set_morph("gcweightshoulder", -0.10);
        p.set_morph("gcweightupperarm", 0.10);
        p.set_morph("gcweightbelly", -0.30);
        p.set_morph("gcweightmuffin", -0.70);
        p.set_morph("gcweighthip", -0.90);
        p.set_morph("gcweightbutt", -0.20);
        p.set_morph("gcweightthigh", -0.30);
        p.set_morph("gcweightcalf", -0.60);
        p.set_morph("gchipheight", 0.20);
        p.set_morph("gcbutt", 0.10);
        out.push(("jason_npc_bledar_fighter".into(), p));
    }

    // 18. NPC: Castro / Dardan (Exact retail cs_castro / cs_dardan / cs_jasir V-taper mr1 vector)
    {
        let mut p = BodyPreset::stock("NPC: Castro / Dardan (V-Taper)", BodyGender::Male);
        p.author = "Rockstar the Xbox title (cs_castro / cs_dardan)".into();
        p.description = "Exact retail body shape of Castro, Dardan & Jasir: lean 0.9 full-body athletic muscle with clean V-taper (M=+10.8, W=-1.8).".into();
        p.normal_tier = NormalTier::SixPackAbs;
        p.set_morph("gcmuscleback", 0.90);
        p.set_morph("gcmusclebelly", 0.90);
        p.set_morph("gcmusclebutt", 0.90);
        p.set_morph("gcmusclecalf", 0.90);
        p.set_morph("gcmusclechest", 0.90);
        p.set_morph("gcmuscleforearm", 0.90);
        p.set_morph("gcmusclehip", 0.90);
        p.set_morph("gcmusclemuffin", 0.90);
        p.set_morph("gcmuscleneck", 0.90);
        p.set_morph("gcmuscleshoulder", 0.90);
        p.set_morph("gcmusclethigh", 0.90);
        p.set_morph("gcmuscleupperarm", 0.90);
        p.set_morph("gcchestheight", 0.20);
        p.set_morph("gcweightback", -0.40);
        p.set_morph("gcweightchest", -0.40);
        p.set_morph("gcweightupperarm", -0.30);
        p.set_morph("gcweightshoulder", -0.30);
        p.set_morph("gcweightbelly", -0.20);
        p.set_morph("gcweightneck", -0.20);
        out.push(("jason_npc_castro_vtaper".into(), p));
    }

    // 19. NPC: Boobie Ike (Exact retail cs_boobie_ike heavy imposing boss mr1 vector)
    {
        let mut p = BodyPreset::stock("NPC: Boobie Ike (Heavy Boss)", BodyGender::Male);
        p.author = "Rockstar the Xbox title (cs_boobie_ike)".into();
        p.description = "Exact retail body shape of Boobie Ike (cs_boobie_ike): broad, heavy, imposing boss build with bulky male Lv4 normal maps.".into();
        p.normal_tier = NormalTier::Ripped;
        p.set_morph("gcweightback", 0.70);
        p.set_morph("gcweightchest", 0.60);
        p.set_morph("gcweightshoulder", 0.60);
        p.set_morph("gcweightneck", 0.60);
        p.set_morph("gcweightupperarm", 0.50);
        p.set_morph("gcweightforearm", 0.60);
        p.set_morph("gcweightbelly", 0.50);
        p.set_morph("gcweightmuffin", 0.50);
        p.set_morph("gcweighthip", 0.60);
        p.set_morph("gcweightbutt", 0.60);
        p.set_morph("gcweightthigh", 0.40);
        p.set_morph("gcweightcalf", 0.30);
        p.set_morph("gcmusclechest", 0.40);
        p.set_morph("gcmuscleupperarm", 0.20);
        p.set_morph("gcmuscleback", 0.20);
        p.set_morph("gcmusclebiceps", 0.20);
        p.set_morph("gcchestheight", -0.20);
        p.set_morph("gchipheight", 0.40);
        out.push(("jason_npc_boobie_ike".into(), p));
    }

    // 20. NPC: Linebacker Male (Exact retail common.rpf PED_BODYSHAPE_LINEBACKERMALE, strictly male-proportioned)
    {
        let mut p = BodyPreset::stock("NPC: Linebacker (Powerhouse)", BodyGender::Male);
        p.author = "Rockstar the Xbox title (PED_BODYSHAPE_LINEBACKERMALE)".into();
        p.description = "Exact retail PED_BODYSHAPE_LINEBACKERMALE powerhouse build: maxed 1.0 muscle + 0.75 heavy athletic mass across every male group + bulky Lv4 male normal maps.".into();
        p.normal_tier = NormalTier::Ripped;
        p.set_morph("gcmuscleback", 1.00);
        p.set_morph("gcmusclebelly", 1.00);
        p.set_morph("gcmusclebutt", 1.00);
        p.set_morph("gcmusclecalf", 1.00);
        p.set_morph("gcmusclechest", 1.00);
        p.set_morph("gcmuscleforearm", 1.00);
        p.set_morph("gcmusclehip", 1.00);
        p.set_morph("gcmusclemuffin", 1.00);
        p.set_morph("gcmuscleneck", 1.00);
        p.set_morph("gcmuscleshoulder", 1.00);
        p.set_morph("gcmusclethigh", 1.00);
        p.set_morph("gcmuscleupperarm", 1.00);
        p.set_morph("gcmusclebiceps", 0.90);
        p.set_morph("gcmuscletriceps", 0.85);
        p.set_morph("gcweightback", 0.75);
        p.set_morph("gcweightbelly", 0.75);
        p.set_morph("gcweightbutt", 0.75);
        p.set_morph("gcweightcalf", 0.75);
        p.set_morph("gcweightchest", 0.75);
        p.set_morph("gcweightforearm", 0.75);
        p.set_morph("gcweighthip", 0.75);
        p.set_morph("gcweightmuffin", 0.75);
        p.set_morph("gcweightneck", 0.75);
        p.set_morph("gcweightshoulder", 0.75);
        p.set_morph("gcweightthigh", 0.75);
        p.set_morph("gcweightupperarm", 0.75);
        p.set_morph("gcbutt", 0.25);
        out.push(("jason_npc_linebacker_male".into(), p));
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

    pub fn face_presets_dir(&self) -> PathBuf {
        self.root.join("face_presets")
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
    /// - One-time additive seed for the Jason Level 5 Steroid + Jacked Male NPC presets
    ///   (`.seeded_jason_npcs_v1`) so existing installs gain them without overwriting user presets.
    pub fn ensure_initialized(&self) -> Result<(), String> {
        fs::create_dir_all(self.presets_dir()).map_err(|e| format!("create presets dir: {e}"))?;
        let _ = fs::create_dir_all(self.face_presets_dir());
        let existing = self.load_all_presets();
        let has_female = existing.values().any(|p| p.gender == BodyGender::Female);
        let has_male = existing.values().any(|p| p.gender == BodyGender::Male);
        let jason_npc_marker = self.root.join(".seeded_jason_npcs_v1");
        let need_jason_npcs = !jason_npc_marker.is_file();
        if !has_female || !has_male || need_jason_npcs {
            const JASON_NPC_SLUGS: &[&str] = &[
                "jason_steroid_bodybuilder_lv5",
                "jason_npc_manny_muscles",
                "jason_npc_mister_mangrove",
                "jason_npc_bones_shredded",
                "jason_npc_bledar_fighter",
                "jason_npc_castro_vtaper",
                "jason_npc_boobie_ike",
                "jason_npc_linebacker_male",
            ];
            for (slug, preset) in builtin_starter_presets() {
                let want = (preset.gender == BodyGender::Female && !has_female)
                    || (preset.gender == BodyGender::Male && !has_male)
                    || (need_jason_npcs && JASON_NPC_SLUGS.contains(&slug.as_str()));
                if want && !existing.contains_key(&slug) {
                    let _ = self.save_preset(&slug, &preset);
                }
            }
            if need_jason_npcs {
                let _ = fs::write(&jason_npc_marker, "1\n");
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

    pub fn list_face_preset_slugs(&self) -> Vec<String> {
        let Ok(rd) = fs::read_dir(self.face_presets_dir()) else {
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

    pub fn load_all_face_presets(&self) -> BTreeMap<String, FacePreset> {
        let mut map = BTreeMap::new();
        for slug in self.list_face_preset_slugs() {
            if let Ok(p) = self.load_face_preset(&slug) {
                map.insert(slug, p);
            }
        }
        map
    }

    pub fn face_preset_path(&self, slug: &str) -> PathBuf {
        self.face_presets_dir().join(format!("{}.json", slugify(slug)))
    }

    pub fn load_face_preset(&self, slug: &str) -> Result<FacePreset, String> {
        let path = self.face_preset_path(slug);
        let text = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("parse {}: {e}", path.display()))
    }

    pub fn save_face_preset(&self, slug: &str, preset: &FacePreset) -> Result<PathBuf, String> {
        fs::create_dir_all(self.face_presets_dir()).map_err(|e| format!("mkdir: {e}"))?;
        let path = self.face_preset_path(slug);
        write_json_atomic(&path, preset)?;
        Ok(path)
    }

    pub fn delete_face_preset(&self, slug: &str) -> Result<(), String> {
        let path = self.face_preset_path(slug);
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
        if let Ok(rd) = fs::read_dir(self.face_presets_dir()) {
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

        // Verify Jason Lv5 Steroid + Jacked Male NPC presets exist, are strictly Male, and have ZERO female channels.
        let fem_only: &[&str] = &[
            "gcbreasts",
            "gcbreastheight",
            "gcbreastspacing",
            "gccleavage",
            "gcplasticbreasts",
        ];
        for req_slug in [
            "jason_steroid_bodybuilder_lv5",
            "jason_npc_manny_muscles",
            "jason_npc_mister_mangrove",
            "jason_npc_bones_shredded",
            "jason_npc_bledar_fighter",
            "jason_npc_castro_vtaper",
            "jason_npc_boobie_ike",
            "jason_npc_linebacker_male",
        ] {
            let (_, p) = presets
                .iter()
                .find(|(s, _)| s == req_slug)
                .unwrap_or_else(|| panic!("missing male starter preset {req_slug}"));
            assert_eq!(p.gender, BodyGender::Male, "{req_slug} must be Male");
            assert!(p.is_compatible_with(CharacterSlot::Jason));
            assert!(!p.is_compatible_with(CharacterSlot::Lucia));
            for fc in fem_only {
                assert_eq!(
                    p.get_morph(fc),
                    0.0,
                    "male preset {req_slug} must not set female-only channel {fc}"
                );
            }
        }
    }

    #[test]
    fn facepaint_style_roundtrip_and_details_sig() {
        let mut keys = std::collections::HashSet::new();
        for (idx, &st) in FacepaintStyle::ALL.iter().enumerate() {
            assert_eq!(st.to_u8() as usize, idx);
            assert_eq!(FacepaintStyle::from_u8(st.to_u8()), st);
            if st == FacepaintStyle::Off {
                assert_eq!(st.preset_hash(), 0);
            } else {
                assert_ne!(st.preset_hash(), 0);
                assert!(
                    keys.insert((st.preset_hash(), st.extra_stream_hash())),
                    "duplicate facepaint (hash, extra_stream) for {st:?}"
                );
            }
        }
        for (idx, &col) in FacepaintColor::ALL.iter().enumerate() {
            assert_eq!(col.to_u8() as usize, idx);
            assert_eq!(FacepaintColor::from_u8(col.to_u8()), col);
            if col == FacepaintColor::Default {
                assert!(col.rgb().is_none());
            } else {
                assert!(col.rgb().is_some());
            }
        }
        // Verify legacy preset aliases deserialize cleanly (e.g. saved "Goth Lucia").
        for (raw, expect) in [
            ("\"white_full_face\"", FacepaintStyle::FullFaceLipSafe),
            ("\"magenta_full_face\"", FacepaintStyle::FullFaceSmeared),
            ("\"blue_v_stripe\"", FacepaintStyle::VStripe),
            ("\"teal_war_paint\"", FacepaintStyle::WarPaint),
            ("\"white_tribal\"", FacepaintStyle::Tribal),
            ("\"blue_eye_stripes\"", FacepaintStyle::EyeStripes),
            ("\"teal_nose_stripe\"", FacepaintStyle::NoseStripe),
            ("\"white_nose_zinc\"", FacepaintStyle::NoseZinc),
            ("\"magenta_lower_face\"", FacepaintStyle::LowerFace),
            ("\"black_jaw_paint\"", FacepaintStyle::JawPaint),
            ("\"black_full_face\"", FacepaintStyle::SootFullFace),
        ] {
            let parsed: FacepaintStyle = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, expect, "legacy alias {raw}");
        }

        let mut d = BodyDetails::default();
        assert_eq!(d.pack_facepaint_u32(), 0);
        d.facepaint_style = FacepaintStyle::FullFaceLipSafe;
        d.facepaint_color = FacepaintColor::CrimsonRed;
        d.facepaint_opacity = 0.85;
        assert!(!d.is_default());
        let sig1 = d.skin_overlay_sig();
        assert_ne!(sig1, 0);
        let fp_bits = d.pack_facepaint_u32();
        let u = BodyDetails::unpack_parts(d.pack_u64(), fp_bits);
        assert_eq!(u.facepaint_style, FacepaintStyle::FullFaceLipSafe);
        assert_eq!(u.facepaint_color, FacepaintColor::CrimsonRed);
        assert!((u.facepaint_opacity - 0.85).abs() < 1e-4);

        // Changing color alone MUST dirty skin_overlay_sig so ped composer re-packs Mode 8 tint.
        d.facepaint_color = FacepaintColor::Purple;
        assert_ne!(d.skin_overlay_sig(), sig1);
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

    #[test]
    fn facepaint_finish_pack_layers_and_sig() {
        assert!(FacepaintStyle::Off.layers().is_empty());
        for &style in &FacepaintStyle::ALL[1..] {
            let layers = style.layers();
            assert!(!layers.is_empty(), "{style:?} must have at least 1 BC4 mask layer");
            assert!(layers.len() <= 4, "{style:?} exceeds 4-layer cap");
            for l in layers {
                assert_ne!(l.mask_hash, 0, "{style:?} has zero mask_hash");
            }
        }
        assert_eq!(FacepaintStyle::CamoFull.layers().len(), 4);
        assert_eq!(FacepaintStyle::SootFullFace.layers().len(), 2);

        let mut d = BodyDetails::default();
        assert_eq!(d.facepaint_finish, FacepaintFinish::Glossy);
        d.facepaint_style = FacepaintStyle::FullFaceMask;
        d.facepaint_color = FacepaintColor::HotPink;
        d.facepaint_opacity = 0.85;
        let sig_gloss = d.skin_overlay_sig();

        for fin in FacepaintFinish::ALL {
            d.facepaint_finish = fin;
            let fp = d.pack_facepaint_u32();
            let unpacked = BodyDetails::unpack_parts(d.pack_u64(), fp);
            assert_eq!(unpacked.facepaint_style, FacepaintStyle::FullFaceMask);
            assert_eq!(unpacked.facepaint_color, FacepaintColor::HotPink);
            assert_eq!(unpacked.facepaint_finish, fin);
            assert!((unpacked.facepaint_opacity - 0.85).abs() < 1e-4);
        }

        d.facepaint_finish = FacepaintFinish::WetGloss;
        assert_ne!(d.skin_overlay_sig(), sig_gloss);
        d.facepaint_finish = FacepaintFinish::Matte;
        assert_ne!(d.skin_overlay_sig(), sig_gloss);
    }

    #[test]
    fn face_preset_separation_and_store_roundtrip() {
        // 1. Switching Body Preset preserves Face settings 100% untouched.
        let mut active = BodyPreset::stock("Curvy", BodyGender::Female);
        active.set_morph("gcbreasts", 0.9);
        active.details.body_oil = 0.5;
        active.details.facepaint_style = FacepaintStyle::FullFaceMask;
        active.details.facepaint_color = FacepaintColor::White;
        active.details.facepaint_finish = FacepaintFinish::Glossy;
        active.details.facepaint_opacity = 0.95;
        active.details.eyebrow_color = HairColorChoice::JetBlack;
        active.lips.apply_preset(LipShapePreset::FullPlump, false);
        active.grooming.insert("0x11111111".into(), "0x22222222:0x33333333".into());

        let mut new_body = BodyPreset::stock("Athletic", BodyGender::Female);
        new_body.set_morph("gcmusclebelly", 0.85);
        new_body.normal_tier = NormalTier::SixPackAbs;
        new_body.details.cellulite = 0.25;
        new_body.details.body_oil = 0.0;

        active.apply_body_only_from(&new_body);
        assert_eq!(active.name, "Athletic");
        assert_eq!(active.get_morph("gcbreasts"), 0.0);
        assert_eq!(active.get_morph("gcmusclebelly"), 0.85);
        assert_eq!(active.normal_tier, NormalTier::SixPackAbs);
        assert_eq!(active.details.cellulite, 0.25);
        assert_eq!(active.details.body_oil, 0.0);
        // Face fields MUST remain untouched!
        assert_eq!(active.details.facepaint_style, FacepaintStyle::FullFaceMask);
        assert_eq!(active.details.facepaint_color, FacepaintColor::White);
        assert_eq!(active.details.facepaint_opacity, 0.95);
        assert_eq!(active.details.eyebrow_color, HairColorChoice::JetBlack);
        assert_eq!(active.lips.preset, LipShapePreset::FullPlump);
        assert_eq!(active.grooming.get("0x11111111").map(String::as_str), Some("0x22222222:0x33333333"));

        // 2. Switching Face Preset preserves Body settings 100% untouched.
        let mut face = FacePreset::stock("Goth Look", BodyGender::Female);
        face.facepaint_style = FacepaintStyle::FullFaceLipSafe;
        face.facepaint_color = FacepaintColor::Porcelain;
        face.facepaint_opacity = 0.80;
        face.eyebrow_color = HairColorChoice::Platinum;
        face.lips.apply_preset(LipShapePreset::PoutyDoll, false);
        face.grooming.insert("0xaaaaaaaa".into(), "0xbbbbbbbb:0xcccccccc".into());

        active.apply_face_from(&face);
        assert_eq!(active.name, "Athletic");
        assert_eq!(active.get_morph("gcmusclebelly"), 0.85);
        assert_eq!(active.normal_tier, NormalTier::SixPackAbs);
        assert_eq!(active.details.facepaint_style, FacepaintStyle::FullFaceLipSafe);
        assert_eq!(active.details.facepaint_color, FacepaintColor::Porcelain);
        assert_eq!(active.details.eyebrow_color, HairColorChoice::Platinum);
        assert_eq!(active.lips.preset, LipShapePreset::PoutyDoll);
        assert_eq!(active.grooming.get("0xaaaaaaaa").map(String::as_str), Some("0xbbbbbbbb:0xcccccccc"));

        // 3. Clearing body to stock keeps face intact, and vice versa.
        active.clear_body_to_stock();
        assert!(active.is_body_vanilla_passthrough());
        assert!(active.has_any_face_data());
        assert!(!active.is_vanilla_passthrough());

        // 4. Backward-compatible CharacterAssignments deserialization + BodyStore FacePreset roundtrip.
        let legacy_json = r#"{"schema_version":1,"enabled":true,"apply_to_npcs":true,"revision":3,"characters":{"lucia":"goth_lucia"}}"#;
        let mut assign: CharacterAssignments = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(assign.preset_for(CharacterSlot::Lucia), "goth_lucia");
        assert_eq!(assign.face_preset_for(CharacterSlot::Lucia), "");
        assign.set_face_preset(CharacterSlot::Lucia, "goth_look");
        assert_eq!(assign.face_preset_for(CharacterSlot::Lucia), "goth_look");

        let dir = std::env::temp_dir().join(format!(
            "vi_body_face_preset_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let store = BodyStore::new(dir.clone());
        store.ensure_initialized().unwrap();
        let fp_before = store.fingerprint();
        store.save_face_preset("goth_look", &face).unwrap();
        let loaded = store.load_face_preset("goth_look").unwrap();
        assert_eq!(loaded, face);
        assert_eq!(store.list_face_preset_slugs(), vec!["goth_look".to_owned()]);
        assert_ne!(store.fingerprint(), fp_before);
        store.delete_face_preset("goth_look").unwrap();
        assert!(store.list_face_preset_slugs().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn eye_color_and_head_ethnicity_pack_roundtrip_and_face_isolation() {
        // Every non-default EyeColor has a unique non-zero 64-bit iris hash and clean u8 roundtrip.
        let mut eye_hashes = std::collections::HashSet::new();
        for eye in EyeColor::ALL {
            assert_eq!(EyeColor::from_u8(eye.to_u8()), eye);
            let h = eye.albedo_hash();
            if eye == EyeColor::Default {
                assert_eq!(h, 0);
            } else {
                assert_ne!(h, 0);
                assert!(eye_hashes.insert(h), "duplicate eye hash for {eye:?}");
            }
        }
        assert_eq!(eye_hashes.len(), 13);

        // Every non-default HeadEthnicity has distinct gender-matched (albedo, normal) pairs.
        let mut head_albs = std::collections::HashSet::new();
        for eth in HeadEthnicity::ALL {
            assert_eq!(HeadEthnicity::from_u8(eth.to_u8()), eth);
            for is_male in [false, true] {
                let tex = eth.textures(is_male);
                if eth == HeadEthnicity::Default {
                    assert!(tex.is_none());
                } else {
                    let (alb, nrm) = tex.expect("non-default ethnicity must have textures");
                    assert_ne!(alb, 0);
                    assert_ne!(nrm, 0);
                    assert!(head_albs.insert((is_male, alb)), "duplicate head albedo for {eth:?} male={is_male}");
                }
            }
        }

        // Every non-default BodySkinShade has distinct gender-matched (alias, canonical) upper/lower
        // and dedicated male genital albedos.
        let mut body_up = std::collections::HashSet::new();
        let mut body_lo = std::collections::HashSet::new();
        let mut male_gen = std::collections::HashSet::new();
        for shade in BodySkinShade::ALL {
            assert_eq!(BodySkinShade::from_u8(shade.to_u8()), shade);
            let mg = shade.male_genitals_albedo();
            if shade == BodySkinShade::MatchEthnicity {
                assert!(mg.is_none());
            } else {
                let mh = mg.expect("male genitals albedo");
                assert_ne!(mh, 0);
                assert!(male_gen.insert(mh), "duplicate male genitals albedo for {shade:?}");
            }
            for is_male in [false, true] {
                let up = shade.upper_albedo(is_male);
                let lo = shade.lower_albedo(is_male);
                if shade == BodySkinShade::MatchEthnicity {
                    assert!(up.is_none() && lo.is_none());
                } else {
                    let (ua, uc) = up.expect("upper body albedo");
                    let (la, lc) = lo.expect("lower body albedo");
                    assert!(ua != 0 && uc != 0 && la != 0 && lc != 0);
                    assert!(body_up.insert((is_male, ua)), "duplicate upper alias for {shade:?} male={is_male}");
                    assert!(body_lo.insert((is_male, la)), "duplicate lower alias for {shade:?} male={is_male}");
                }
            }
        }
        // Every non-default HeadEthnicity maps to a valid neck-matched BodySkinShade.
        for eth in HeadEthnicity::ALL {
            let def = eth.default_body_skin_shade();
            if eth == HeadEthnicity::Default {
                assert!(def.is_none());
            } else {
                assert!(def.is_some());
            }
        }

        // BodyDetails pack/unpack roundtrip preserves eye_color, head_ethnicity, and body_skin_shade cleanly.
        let d = BodyDetails {
            eye_color: EyeColor::EmeraldGreen,
            head_ethnicity: HeadEthnicity::EastAsian,
            body_skin_shade: BodySkinShade::DeepEbony,
            ..Default::default()
        };
        assert!(!d.is_default());
        assert_ne!(d.appearance_sig(), 0);
        assert_eq!(d.effective_body_skin_shade(), Some(BodySkinShade::DeepEbony));
        let d_match = BodyDetails {
            head_ethnicity: HeadEthnicity::African,
            ..Default::default()
        };
        assert_eq!(d_match.effective_body_skin_shade(), Some(BodySkinShade::RichBrown));
        let d2 = BodyDetails::unpack_all(d.pack_u64(), d.pack_facepaint_u32(), d.pack_appearance_u32());
        assert_eq!(d2.eye_color, EyeColor::EmeraldGreen);
        assert_eq!(d2.head_ethnicity, HeadEthnicity::EastAsian);
        assert_eq!(d2.body_skin_shade, BodySkinShade::DeepEbony);

        // Switching Body Preset keeps EyeColor + HeadEthnicity + BodySkinShade intact; FacePreset saves/loads them.
        let mut active = BodyPreset::stock("Curvy", BodyGender::Female);
        active.details.eye_color = EyeColor::OceanBlue;
        active.details.head_ethnicity = HeadEthnicity::African;
        active.details.body_skin_shade = BodySkinShade::DeepEbony;
        let new_body = BodyPreset::stock("Athletic", BodyGender::Female);
        active.apply_body_only_from(&new_body);
        assert_eq!(active.details.eye_color, EyeColor::OceanBlue);
        assert_eq!(active.details.head_ethnicity, HeadEthnicity::African);
        assert_eq!(active.details.body_skin_shade, BodySkinShade::DeepEbony);

        let face = FacePreset::from_draft("Blue Eyes", CharacterSlot::Lucia, &active, BTreeMap::new());
        assert_eq!(face.eye_color, EyeColor::OceanBlue);
        assert_eq!(face.head_ethnicity, HeadEthnicity::African);
        assert_eq!(face.body_skin_shade, BodySkinShade::DeepEbony);
        assert!(!face.is_neutral());
        active.clear_face_to_stock();
        assert_eq!(active.details.eye_color, EyeColor::Default);
        assert_eq!(active.details.head_ethnicity, HeadEthnicity::Default);
        assert_eq!(active.details.body_skin_shade, BodySkinShade::MatchEthnicity);
        active.apply_face_from(&face);
        assert_eq!(active.details.eye_color, EyeColor::OceanBlue);
        assert_eq!(active.details.head_ethnicity, HeadEthnicity::African);
        assert_eq!(active.details.body_skin_shade, BodySkinShade::DeepEbony);
    }
}
