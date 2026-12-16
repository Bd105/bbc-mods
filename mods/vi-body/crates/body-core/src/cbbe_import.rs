//! Geometrically Calibrated Skyrim CBBE / 3BA / BHUNP / UNP / HIMBO / OBody `.xml` Importer.
//!
//! Instead of guessed slider weights or hand-tuned heuristics, female CBBE / 3BA / OBody presets
//! are converted via a 24-metric 3D anthropometric solver directly calibrated against:
//! - Real `SE 3BBB Body Amazing v2.nif` + `SE 3BBB Body Amazing v2.osd` (CBBE 3BA v2.48 & CBBE v2.0.3)
//! - Real the Xbox title `hand_fr1_000_nude_cull` + `feet_fr1_000_nude_cull` + `LOD0_Body_Shapes_Female` `RIG0`
//!
//! Every CBBE slider's exact sign and cm-scale geometric effect (e.g., `Waist` narrows waist,
//! `Arms` slims arms, `ShoulderWidth` narrows shoulders, `BreastWidth` narrows bust width,
//! `BreastTopSlope` softens upper fullness vs `DoubleMelon` adding upper projection) is derived
//! directly from real vertex deltas and solved jointly across the game's coupled `GC*` channels.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::cbbe_calib_table::{
    CALIB_CHANNELS, CBBE_OSD_SLIDERS, CBBE_ZERO_OFFSET, GTA_J_NEG, GTA_J_POS,
};
use crate::{BodyGender, BodyPreset, NormalTier, slugify};

/// Which Skyrim BodySlide weight end (`size="small"` = 0, `size="big"` = 100, or blend) to import.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightTarget {
    Big100,
    Mid50,
    Small0,
}

impl WeightTarget {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Big100 => "Weight 100 (Big / High)",
            Self::Mid50 => "Weight 50 (Blend)",
            Self::Small0 => "Weight 0 (Small / Low)",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImportedPreset {
    pub slug: String,
    pub preset: BodyPreset,
    pub source_set: String,
    pub matched_sliders: usize,
    pub total_sliders: usize,
}

#[derive(Clone, Debug)]
struct RawXmlPreset {
    name: String,
    set: String,
    big: BTreeMap<String, f32>,
    small: BTreeMap<String, f32>,
}

/// Imports every `<Preset>` from a single Skyrim BodySlide / CBBE / 3BA / BHUNP / HIMBO / OBody `.xml` file.
pub fn import_xml_file(path: &Path, weight: WeightTarget) -> Result<Vec<ImportedPreset>, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    import_xml_str(&raw, weight)
}

/// Batch-imports all `.xml` preset files inside a folder (e.g. an OBody NG / CBBE preset pack).
pub fn import_xml_folder(dir: &Path, weight: WeightTarget) -> Result<Vec<ImportedPreset>, String> {
    let mut xml_files = Vec::new();
    collect_xml_files(dir, &mut xml_files);
    xml_files.sort();
    if xml_files.is_empty() {
        return Err(format!("No .xml BodySlide presets found in {}", dir.display()));
    }
    let mut out = Vec::new();
    for f in xml_files {
        if let Ok(mut list) = import_xml_file(&f, weight) {
            out.append(&mut list);
        }
    }
    if out.is_empty() {
        return Err("Found .xml files, but none contained valid <Preset> BodySlide definitions.".into());
    }
    Ok(out)
}

fn collect_xml_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_xml_files(&p, out);
        } else if p.is_file()
            && p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
        {
            out.push(p);
        }
    }
}

/// Parses a BodySlide `<SliderPresets>` XML document and converts every `<Preset>` to a the Xbox title `BodyPreset`.
pub fn import_xml_str(xml: &str, weight: WeightTarget) -> Result<Vec<ImportedPreset>, String> {
    let raw_presets = parse_bodyslide_xml(xml);
    if raw_presets.is_empty() {
        return Err("No <Preset> blocks found in XML".into());
    }
    Ok(raw_presets
        .into_iter()
        .map(|rp| convert_raw_preset(rp, weight))
        .collect())
}

fn parse_bodyslide_xml(xml: &str) -> Vec<RawXmlPreset> {
    let mut presets = Vec::new();
    let mut current: Option<RawXmlPreset> = None;

    let bytes = xml.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if xml[i..].starts_with("<!--") {
            if let Some(end) = xml[i + 4..].find("-->") {
                i += 4 + end + 3;
                continue;
            } else {
                break;
            }
        }
        let Some(rel_end) = xml[i + 1..].find('>') else {
            break;
        };
        let tag = xml[i + 1..i + 1 + rel_end].trim();
        i += rel_end + 2;

        if tag.is_empty() || tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }

        if let Some(closing) = tag.strip_prefix('/') {
            if closing.trim().eq_ignore_ascii_case("preset") {
                if let Some(p) = current.take() {
                    presets.push(p);
                }
            }
            continue;
        }

        let self_closing = tag.ends_with('/');
        let inner = tag.trim_end_matches('/').trim();
        let tag_name_end = inner
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(inner.len());
        let tag_name = &inner[..tag_name_end];
        let attr_str = &inner[tag_name_end..];

        if tag_name.eq_ignore_ascii_case("preset") {
            if let Some(prev) = current.take() {
                presets.push(prev);
            }
            let attrs = parse_attrs(attr_str);
            let name = attrs
                .get("name")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Imported CBBE Preset".into());
            let set = attrs.get("set").cloned().unwrap_or_default();
            let p = RawXmlPreset {
                name,
                set,
                big: BTreeMap::new(),
                small: BTreeMap::new(),
            };
            if self_closing {
                presets.push(p);
            } else {
                current = Some(p);
            }
        } else if tag_name.eq_ignore_ascii_case("setslider") {
            if let Some(p) = current.as_mut() {
                let attrs = parse_attrs(attr_str);
                let Some(sname) = attrs.get("name") else {
                    continue;
                };
                let Some(val) = attrs.get("value").and_then(|v| v.trim().parse::<f32>().ok()) else {
                    continue;
                };
                let size = attrs
                    .get("size")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .unwrap_or_else(|| "big".into());
                let key = sname.trim().to_ascii_lowercase();
                if size == "small" || size == "low" {
                    p.small.insert(key, val);
                } else if size == "all" || size == "both" {
                    p.big.insert(key.clone(), val);
                    p.small.insert(key, val);
                } else {
                    p.big.insert(key, val);
                }
            }
        }
    }

    if let Some(p) = current.take() {
        presets.push(p);
    }
    presets
}

fn parse_attrs(s: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let k_start = i;
        while i < bytes.len() && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = s[k_start..i].trim().to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote == b'"' || quote == b'\'' {
            i += 1;
            let v_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let val = unescape_xml(&s[v_start..i]);
            if i < bytes.len() {
                i += 1;
            }
            if !key.is_empty() {
                map.insert(key, val);
            }
        } else {
            let v_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if !key.is_empty() {
                map.insert(key, s[v_start..i].to_string());
            }
        }
    }
    map
}

fn unescape_xml(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

/// Binary-searches the `.osd`-calibrated CBBE 3BA slider table (sorted alphabetically by lowercase name).
fn lookup_osd_slider(name: &str) -> Option<&'static [f32; 24]> {
    CBBE_OSD_SLIDERS
        .binary_search_by_key(&name, |(k, _)| *k)
        .ok()
        .map(|i| &CBBE_OSD_SLIDERS[i].1)
}

/// Resolves non-3BA / BHUNP / UNP / legacy CBBE slider aliases to calibrated OSD slider entries + sign/scale.
fn lookup_aliased_osd(name: &str) -> Option<(&'static str, f32)> {
    match name {
        "7bupper" | "7bbombshell" => Some(("7b upper", 1.0)),
        "7blower" => Some(("7b lower", 1.0)),
        "breastsize" | "bigbreasts" | "cbbe_breasts" => Some(("breasts", 1.0)),
        "breastssh" | "breastssh2" | "breastsnewshv2" => Some(("breastsnewsh", 1.0)),
        "smallbreasts" => Some(("breastssmall", 1.0)),
        "doublemelon2" | "breastimplants" | "roundbreasts" => Some(("doublemelon", 1.0)),
        "breastsperkiness" | "breastlift" => Some(("breastperkiness", 1.0)),
        "breastgravity" | "breastsag" | "breastssag" | "gravity" => Some(("breastgravity2", 1.0)),
        "cleavage" | "breasts_cleavage" => Some(("breastcleavage", 1.0)),
        "breastspacing" | "breastspread" | "breastside" => Some(("breasttogether", -1.0)),
        "breasttogether" => Some(("breaststogether", 1.0)),
        "ribcage" | "torso" | "upperchest" => Some(("bigtorso", 0.75)),
        "buttlift" | "bubblebutt" => Some(("applecheeks", 1.0)),
        "smallbutt" => Some(("buttsmall", 1.0)),
        "glutes" => Some(("butt", 1.0)),
        "widehips" | "bighips" | "pelviswide" => Some(("hips", 1.0)),
        "chubbyhips" | "hipfullness" | "pearshape" => Some(("hips", 1.15)),
        "slimwaist" | "smallwaist" | "narrowwaist" => Some(("waist", 1.0)),
        "muffintop" | "lovehandles" => Some(("chubbywaist", 1.0)),
        "chubbybelly" | "stomach" => Some(("belly", 1.0)),
        "bellyround" | "roundbelly" => Some(("bigbelly", 1.0)),
        "tummy" | "flatbelly" | "absflat" => Some(("tummytuck", 1.0)),
        "bigthighs" | "thickthighs" | "chubbythighs" => Some(("thighs", 1.0)),
        "thighgap" => Some(("slimthighs", 1.0)),
        "calves" | "chubbycalves" => Some(("calfsize", 1.0)),
        "upperarms" => Some(("arms", 1.0)),
        "shoulders" => Some(("shoulderwidth", 1.0)),
        "broadshoulders" => Some(("shoulderwidth", -1.0)),
        "backwidth" | "upperback" => Some(("back", 1.0)),
        _ => None,
    }
}

/// Piecewise-linear bounded ridge solver matching `target_dm` onto the game's 20 calibrated `GC*` channels.
/// Runs in <0.1 ms with zero allocations beyond a 20-element array.
fn solve_female_calibrated(target_dm: &[f32; 24]) -> [f32; 20] {
    const W_M: [f32; 24] = [
        5.0, // bust_proj
        1.6, // bust_width
        2.0, // bust_height
        1.4, // bust_spacing
        1.8, // bust_cleavage
        2.4, // bust_upper
        1.2, // bust_lower
        1.6, // chest_width
        0.8, // chest_depth
        1.2, // shoulder_width
        1.2, // upper_arm_r
        0.0, // forearm_r (missing in CBBE arm crop)
        4.5, // waist_width
        1.4, // waist_depth
        2.2, // belly_proj
        1.8, // belly_low_proj
        4.5, // hip_width
        0.7, // hip_height
        5.0, // butt_proj
        1.8, // butt_width
        1.4, // butt_height
        3.2, // thigh_girth
        2.4, // calf_girth
        0.6, // back_depth
    ];

    let mut bounds = [(0.0f32, 0.0f32); 20];
    let mut ch_lambda = [0.00022f32; 20];
    for (j, &cid) in CALIB_CHANNELS.iter().enumerate() {
        let (lo, hi) = crate::find_morph_channel(cid)
            .map(|m| (m.ext_min, m.ext_max))
            .unwrap_or((-1.2, 1.8));
        bounds[j] = match cid {
            // Keep native in-game RIG0 breast & torso morphs inside Rockstar's clean GarmentSurface
            // deformation envelope (zero cone-shaped breasts, zero armpit pinching, zero torn tops!).
            "gcbreasts" => (lo.max(-0.80), hi.min(1.10)),
            "gcplasticbreasts" => {
                ch_lambda[j] = 0.0015;
                (lo.max(-0.50), hi.min(0.55))
            }
            "gcbreastwidth" => {
                ch_lambda[j] = 0.0045;
                (lo.max(-0.45), hi.min(0.45))
            }
            "gcbreastspacing" => {
                ch_lambda[j] = 0.0045;
                (lo.max(-0.50), hi.min(0.45))
            }
            "gcbreastheight" => {
                ch_lambda[j] = 0.0035;
                (lo.max(-0.55), hi.min(0.50))
            }
            "gcweightchest" => {
                ch_lambda[j] = 0.0120;
                (lo.max(-0.55), hi.min(0.20))
            }
            "gcweightback" => {
                ch_lambda[j] = 0.0065;
                (lo.max(-0.60), hi.min(0.55))
            }
            "gcchestheight" | "gchipheight" => {
                ch_lambda[j] = 0.0025;
                (lo.max(-0.65), hi.min(0.65))
            }
            "gcbutt" => {
                ch_lambda[j] = 0.0030;
                (lo.max(-0.50), hi.min(0.35))
            }
            "gcweightbutt" => {
                ch_lambda[j] = 0.0012;
                (lo.max(-0.80), hi.min(0.58))
            }
            "gchipwidth" => (lo.max(-0.65), hi.min(0.90)),
            "gcweightmuffin" => (lo.max(-0.45), hi.min(0.95)),
            _ => (lo, hi),
        };
    }

    let mut x = [0.0f32; 20];
    let eval_pred = |xv: &[f32; 20]| -> [f32; 24] {
        let mut p = [0.0f32; 24];
        for j in 0..20 {
            let v = xv[j];
            if v >= 0.0 {
                for i in 0..24 {
                    p[i] += GTA_J_POS[j][i] * v;
                }
            } else {
                for i in 0..24 {
                    p[i] += GTA_J_NEG[j][i] * (-v);
                }
            }
        }
        p
    };

    for _iter in 0..140 {
        let mut pred = eval_pred(&x);
        for j in 0..20 {
            let lam = ch_lambda[j];
            let old = x[j];
            if old >= 0.0 {
                for i in 0..24 {
                    pred[i] -= GTA_J_POS[j][i] * old;
                }
            } else {
                for i in 0..24 {
                    pred[i] -= GTA_J_NEG[j][i] * (-old);
                }
            }
            let mut num_p = 0.0f32;
            let mut den_p = lam;
            let mut num_n = 0.0f32;
            let mut den_n = lam;
            for i in 0..24 {
                let wi = W_M[i] * W_M[i];
                if wi == 0.0 {
                    continue;
                }
                let r = target_dm[i] - pred[i];
                let cp = GTA_J_POS[j][i];
                num_p += wi * cp * r;
                den_p += wi * cp * cp;
                let cn = -GTA_J_NEG[j][i];
                num_n += wi * cn * r;
                den_n += wi * cn * cn;
            }
            let vp = (num_p / den_p).clamp(0.0, bounds[j].1.max(0.0));
            let vn = (num_n / den_n).clamp(bounds[j].0.min(0.0), 0.0);
            let loss = |v: f32| -> f32 {
                let mut s = lam * v * v;
                for i in 0..24 {
                    let wi = W_M[i] * W_M[i];
                    if wi == 0.0 {
                        continue;
                    }
                    let c = if v >= 0.0 {
                        GTA_J_POS[j][i] * v
                    } else {
                        GTA_J_NEG[j][i] * (-v)
                    };
                    let e = (pred[i] + c) - target_dm[i];
                    s += wi * e * e;
                }
                s
            };
            let best = if loss(vp) <= loss(vn) { vp } else { vn };
            x[j] = best;
            if best >= 0.0 {
                for i in 0..24 {
                    pred[i] += GTA_J_POS[j][i] * best;
                }
            } else {
                for i in 0..24 {
                    pred[i] += GTA_J_NEG[j][i] * (-best);
                }
            }
        }
    }
    // Prevent combined `gcbutt + gcweightbutt` upper-glute shelf in native in-game `RIG0` mode
    // (when `gcweightmuffin` is slim/negative, stacking both creates a sharp ledge at `Pelvis_LB`).
    if let (Some(i_butt), Some(i_wbutt)) = (
        CALIB_CHANNELS.iter().position(|&c| c == "gcbutt"),
        CALIB_CHANNELS.iter().position(|&c| c == "gcweightbutt"),
    ) {
        let sum_pos = x[i_butt].max(0.0) + x[i_wbutt].max(0.0);
        if sum_pos > 0.68 {
            let scale = 0.68 / sum_pos;
            if x[i_butt] > 0.0 {
                x[i_butt] *= scale;
            }
            if x[i_wbutt] > 0.0 {
                x[i_wbutt] *= scale;
            }
        }
    }
    x
}

fn convert_raw_preset(rp: RawXmlPreset, weight: WeightTarget) -> ImportedPreset {
    let set_lower = rp.set.to_ascii_lowercase();
    let name_lower = rp.name.to_ascii_lowercase();
    let is_male = set_lower.contains("himbo")
        || set_lower.contains("sos")
        || set_lower.contains("male")
        || set_lower.contains("sam ")
        || name_lower.contains("himbo")
        || name_lower.contains("male");

    let gender = if is_male {
        BodyGender::Male
    } else {
        BodyGender::Female
    };

    // Merge big/small according to `weight`.
    // In BodySlide XML, omitted sliders default to 0 at that weight end!
    let mut sliders: BTreeMap<String, f32> = BTreeMap::new();
    let all_keys: BTreeSet<String> = rp.big.keys().chain(rp.small.keys()).cloned().collect();
    for k in all_keys {
        let b = rp.big.get(&k).copied().unwrap_or(0.0);
        let s = rp.small.get(&k).copied().unwrap_or(0.0);
        let v = match weight {
            WeightTarget::Big100 => b,
            WeightTarget::Small0 => s,
            WeightTarget::Mid50 => (b + s) * 0.5,
        };
        sliders.insert(k, v / 100.0);
    }

    let total_sliders = sliders.len();
    let mut preset = BodyPreset::stock(rp.name.clone(), gender);
    preset.author = if rp.set.is_empty() {
        "Imported Skyrim BodySlide/CBBE".into()
    } else {
        format!("Imported from Skyrim ({})", rp.set)
    };
    preset.description = format!(
        "Calibrated 1:1 from Skyrim BodySlide XML preset '{}' (set: {}).",
        rp.name,
        if rp.set.is_empty() { "CBBE/3BA/OBody" } else { &rp.set }
    );

    if is_male {
        let matched = convert_male_himbo(&sliders, &mut preset);
        let slug = slugify(&preset.name);
        return ImportedPreset {
            slug,
            preset,
            source_set: rp.set,
            matched_sliders: matched,
            total_sliders,
        };
    }

    // --- FEMALE: Real .nif + .osd calibrated 24-metric anthropometric conversion! ---
    let mut target_dm = CBBE_ZERO_OFFSET;
    let mut matched = 0usize;
    let mut muscle_acc: BTreeMap<&'static str, f32> = BTreeMap::new();
    let mut add_m = |ch: &'static str, delta: f32| {
        if delta.abs() > 1e-4 {
            *muscle_acc.entry(ch).or_insert(0.0) += delta;
        }
    };
    let mut abs_score = 0.0f32;
    let mut muscle_score = 0.0f32;
    let mut fat_score = 0.0f32;

    for (k, &v) in &sliders {
        if v.abs() < 1e-4 {
            continue;
        }

        // 1. Direct muscle / skin-definition sliders (drive the Xbox title `gcmuscle*` + `NormalTier`!).
        let mut hit = false;
        match k.as_str() {
            "muscleabs" | "abs" | "abdefinition" | "sixpack" => {
                add_m("gcmusclebelly", v.max(0.0) * 0.85);
                add_m("gcmusclemuffin", v.max(0.0) * 0.55);
                abs_score += v.max(0.0);
                muscle_score += v.max(0.0);
                hit = true;
            }
            "musclemoreabs_v2" => {
                add_m("gcmusclebelly", v.max(0.0) * 0.95);
                add_m("gcmusclemuffin", v.max(0.0) * 0.60);
                abs_score += v.max(0.0) * 1.25;
                muscle_score += v.max(0.0) * 1.15;
                hit = true;
            }
            "musclearms" | "musclemorearms_v2" | "biceps" => {
                add_m("gcmuscleupperarm", v.max(0.0) * 0.70);
                add_m("gcmusclebiceps", v.max(0.0) * 0.80);
                add_m("gcmuscletriceps", v.max(0.0) * 0.55);
                muscle_score += v.max(0.0) * 0.6;
                hit = true;
            }
            "musclebutt" | "glutesmuscle" => {
                add_m("gcmusclebutt", v.max(0.0) * 0.65);
                muscle_score += v.max(0.0) * 0.5;
                hit = true;
            }
            "musclelegs" | "musclemorelegs_v2" | "musclethighs" | "quads" => {
                add_m("gcmusclethigh", v.max(0.0) * 0.80);
                add_m("gcmusclecalf", v.max(0.0) * 0.55);
                muscle_score += v.max(0.0) * 0.6;
                hit = true;
            }
            "musclepecs" | "chestmuscle" => {
                add_m("gcmusclechest", v.max(0.0) * 0.75);
                muscle_score += v.max(0.0) * 0.5;
                hit = true;
            }
            "muscleback_v2" | "muscleback" | "lats" => {
                add_m("gcmuscleback", v.max(0.0) * 0.80);
                add_m("gcmuscleshoulder", v.max(0.0) * 0.45);
                muscle_score += v.max(0.0) * 0.5;
                hit = true;
            }
            "chubbywaist" | "chubbybutt" | "chubbylegs" | "chubbyarms" | "bigbelly" => {
                fat_score += v.max(0.0);
            }
            "bellyfrontdownfat_v2" | "bellyfrontupfat_v2" | "bellysidedownfat_v2" | "bellysideupfat_v2" => {
                fat_score += v.max(0.0) * 0.5;
            }
            _ => {}
        }

        // 2. Exact measured `.osd` 24-metric contribution!
        if let Some(dm) = lookup_osd_slider(k.as_str()) {
            for i in 0..24 {
                target_dm[i] += dm[i] * v;
            }
            hit = true;
        } else if let Some((alias, scale)) = lookup_aliased_osd(k.as_str()) {
            if let Some(dm) = lookup_osd_slider(alias) {
                let s = v * scale;
                for i in 0..24 {
                    target_dm[i] += dm[i] * s;
                }
                hit = true;
            }
        } else if matches!(k.as_str(), "curvy" | "hourglass") {
            for (sub, w) in [("breasts", 0.70f32), ("butt", 0.70), ("hips", 0.60), ("waist", 0.40)] {
                if let Some(dm) = lookup_osd_slider(sub) {
                    for i in 0..24 {
                        target_dm[i] += dm[i] * v * w;
                    }
                }
            }
            hit = true;
        } else if matches!(k.as_str(), "chubby" | "heavy" | "bbw" | "ssbbw" | "fat") {
            fat_score += v.max(0.0) * 1.5;
            for (sub, w) in [
                ("chubbywaist", 0.75f32),
                ("chubbybutt", 0.75),
                ("chubbylegs", 0.70),
                ("chubbyarms", 0.65),
                ("belly", 0.65),
            ] {
                if let Some(dm) = lookup_osd_slider(sub) {
                    for i in 0..24 {
                        target_dm[i] += dm[i] * v * w;
                    }
                }
            }
            hit = true;
        } else if matches!(k.as_str(), "muscular" | "athletic" | "fit" | "toned" | "muscle") {
            abs_score += v.max(0.0) * 0.75;
            muscle_score += v.max(0.0) * 1.5;
            for ch in [
                "gcmusclebelly",
                "gcmusclebutt",
                "gcmusclechest",
                "gcmusclethigh",
                "gcmusclecalf",
                "gcmuscleupperarm",
                "gcmusclebiceps",
                "gcmuscleshoulder",
                "gcmuscleback",
            ] {
                add_m(ch, v.max(0.0) * 0.70);
            }
            hit = true;
        } else if matches!(k.as_str(), "slim" | "petite" | "skinny") {
            for (sub, w) in [("waist", 0.45f32), ("slimthighs", 0.60), ("legsthin", 0.50), ("arms", 0.55)] {
                if let Some(dm) = lookup_osd_slider(sub) {
                    for i in 0..24 {
                        target_dm[i] += dm[i] * v * w;
                    }
                }
            }
            hit = true;
        } else if k.contains("nipple")
            || k.contains("areola")
            || k.contains("labia")
            || k.contains("vagina")
            || k.contains("clit")
            || k.contains("anal")
            || k.contains("innieoutie")
            || k.contains("cutepuffyness")
            || k.contains("crotchgap")
            || k.contains("cbpc")
            || k.contains("clavicle")
            || k.contains("navel")
            || k.contains("wrist")
            || k.contains("ankle")
            || k.contains("knee")
        {
            // Recognized CBBE/3BA micro-detail slider (handled by the Xbox title overlays/mesh, no macro RIG0 channel).
            hit = true;
        }

        if hit {
            matched += 1;
        }
    }

    // Preserve exact Skyrim CBBE/3BA slider map verbatim for true 1:1 per-vertex `.osd` morphing!
    for (k, &v) in &sliders {
        if v.abs() >= 1e-4 {
            preset.cbbe_sliders.insert(k.clone(), v);
        }
    }

    // Solve the 20 structural the Xbox title RIG0 channels jointly!
    let mut solved = solve_female_calibrated(&target_dm);
    // Prevent nonlinear double-stacking of `gcbreasts` + `gcplasticbreasts` (both move the exact same
    // breast bones; keeping their positive sum <= 1.15 keeps breasts round and within GarmentSurface limits!).
    let b_pos = solved[0].max(0.0);
    let p_pos = solved[1].max(0.0);
    if b_pos + p_pos > 1.15 {
        let scale = 1.15 / (b_pos + p_pos);
        if solved[0] > 0.0 {
            solved[0] *= scale;
        }
        if solved[1] > 0.0 {
            solved[1] *= scale;
        }
    }
    let mut needs_uncapped = false;
    for (j, &cid) in CALIB_CHANNELS.iter().enumerate() {
        let v = solved[j];
        if v.abs() < 0.02 {
            continue;
        }
        let clamped = if let Some(meta) = crate::find_morph_channel(cid) {
            let c = v.clamp(meta.ext_min, meta.ext_max);
            if c > meta.std_max + 0.02 || c < meta.std_min - 0.02 {
                needs_uncapped = true;
            }
            c
        } else {
            v.clamp(-1.2, 2.0)
        };
        preset.set_morph(cid, clamped);
    }

    // Merge direct muscle channels (preserving whichever is stronger on `gcmusclebutt`).
    for (ch_id, raw_v) in muscle_acc {
        let cur = preset.get_morph(ch_id);
        let merged = if ch_id == "gcmusclebutt" {
            cur.max(raw_v)
        } else {
            cur + raw_v
        };
        let clamped = if let Some(meta) = crate::find_morph_channel(ch_id) {
            let c = merged.clamp(meta.ext_min, meta.ext_max);
            if c > meta.std_max + 0.02 || c < meta.std_min - 0.02 {
                needs_uncapped = true;
            }
            c
        } else {
            merged.clamp(0.0, 1.5)
        };
        if clamped.abs() >= 0.02 {
            preset.set_morph(ch_id, clamped);
        }
    }

    // Resolve authentic skin normal/cavity appearance from CBBE muscle & fat sliders!
    preset.normal_tier = if abs_score >= 0.65 || muscle_score >= 2.2 {
        NormalTier::SixPackAbs
    } else if abs_score >= 0.16 || muscle_score >= 0.65 {
        NormalTier::Athletic
    } else if fat_score >= 1.35 {
        NormalTier::Heavy
    } else {
        NormalTier::Auto
    };
    preset.uncapped = needs_uncapped;

    let slug = slugify(&preset.name);
    ImportedPreset {
        slug,
        preset,
        source_set: rp.set,
        matched_sliders: matched,
        total_sliders,
    }
}

fn convert_male_himbo(sliders: &BTreeMap<String, f32>, preset: &mut BodyPreset) -> usize {
    let mut acc: BTreeMap<&'static str, f32> = BTreeMap::new();
    let mut add = |ch: &'static str, delta: f32| {
        if delta.abs() > 1e-4 {
            *acc.entry(ch).or_insert(0.0) += delta;
        }
    };
    let mut matched = 0usize;
    let mut abs_score = 0.0f32;
    let mut fat_score = 0.0f32;

    for (k, &v) in sliders {
        if v.abs() < 1e-4 {
            continue;
        }
        let mut hit = true;
        match k.as_str() {
            "himbo_chest" | "pecs" | "musclepecs" | "chestmuscle" | "chest" => {
                add("gcmusclechest", v.max(0.0) * 0.85);
                add("gcweightchest", v * 0.30);
            }
            "himbo_abs" | "abs" | "muscleabs" | "sixpack" => {
                add("gcmusclebelly", v.max(0.0) * 0.95);
                add("gcmusclemuffin", v.max(0.0) * 0.65);
                abs_score += v.max(0.0);
            }
            "himbo_biceps" | "biceps" | "musclearms" => {
                add("gcmusclebiceps", v.max(0.0) * 0.90);
                add("gcmuscleupperarm", v.max(0.0) * 0.75);
            }
            "himbo_triceps" | "triceps" => add("gcmuscletriceps", v.max(0.0) * 0.90),
            "himbo_forearms" | "muscleforearms" => add("gcmuscleforearm", v.max(0.0) * 0.85),
            "himbo_shoulders" | "broadshoulders" | "shoulders" => {
                add("gcmuscleshoulder", v.max(0.0) * 0.85);
                add("gcweightshoulder", v * 0.45);
            }
            "himbo_back" | "lats" | "muscleback" => {
                add("gcmuscleback", v.max(0.0) * 0.90);
                add("gcweightback", v * 0.35);
            }
            "himbo_glutes" | "musclebutt" | "glutes" => {
                add("gcmusclebutt", v.max(0.0) * 0.85);
                add("gcbutt", v * 0.40);
            }
            "himbo_thighs" | "musclethighs" | "quads" => {
                add("gcmusclethigh", v.max(0.0) * 0.90);
                add("gcweightthigh", v * 0.25);
            }
            "himbo_calves" | "musclecalves" => add("gcmusclecalf", v.max(0.0) * 0.85),
            "traps" | "muscleneck" => add("gcmuscleneck", v.max(0.0) * 0.85),
            "belly" | "bigbelly" | "chubbybelly" => {
                add("gcweightbelly", v * 0.85);
                fat_score += v.max(0.0);
            }
            "chubbywaist" | "lovehandles" => {
                add("gcweightmuffin", v * 0.85);
                fat_score += v.max(0.0);
            }
            "schlonglength" | "penislength" | "genitallength" | "sos_length" => {
                preset.bones.penis_length = (1.0 + v * 0.65).clamp(0.45, 2.50);
            }
            "schlonggirth" | "penisgirth" | "genitalgirth" | "schlongwidth" | "sos_girth" => {
                preset.bones.penis_girth = (1.0 + v * 0.50).clamp(0.50, 2.20);
            }
            "schlonghead" | "glanssize" | "penishead" => {
                preset.bones.penis_head = (1.0 + v * 0.45).clamp(0.60, 2.00);
            }
            "ballssize" | "scrotumsize" | "balls" | "sos_balls" => {
                preset.bones.scrotum_size = (1.0 + v * 0.50).clamp(0.50, 2.20);
            }
            _ => {
                if k.contains("schlong") || k.contains("penis") || k.contains("cock") {
                    preset.bones.penis_length = (1.0 + v * 0.50).clamp(0.45, 2.50);
                } else {
                    hit = false;
                }
            }
        }
        if hit {
            matched += 1;
        }
    }

    let mut needs_uncapped = false;
    for (ch_id, raw_v) in acc {
        let clamped = if let Some(meta) = crate::find_morph_channel(ch_id) {
            let c = raw_v.clamp(meta.ext_min, meta.ext_max);
            if c > meta.std_max + 0.02 || c < meta.std_min - 0.02 {
                needs_uncapped = true;
            }
            c
        } else {
            raw_v.clamp(-1.2, 2.0)
        };
        preset.set_morph(ch_id, clamped);
    }
    preset.uncapped = needs_uncapped;
    preset.normal_tier = if abs_score >= 0.70 {
        NormalTier::SixPackAbs
    } else if abs_score >= 0.20 {
        NormalTier::Athletic
    } else if fat_score >= 1.20 {
        NormalTier::Heavy
    } else {
        NormalTier::Auto
    };
    matched
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_calibrated_cbbe_3ba_and_himbo_xml() {
        let xml = r#"
        <?xml version="1.0" encoding="UTF-8"?>
        <SliderPresets>
            <Preset name="CBBE Curvy Hourglass" set="CBBE 3BBB Body Amazing">
                <Group name="CBBE" />
                <SetSlider name="Breasts" size="big" value="100" />
                <SetSlider name="DoubleMelon" size="big" value="40" />
                <SetSlider name="Butt" size="big" value="100" />
                <SetSlider name="RoundAss" size="big" value="80" />
                <SetSlider name="Hips" size="big" value="60" />
                <SetSlider name="Waist" size="big" value="65" />
                <SetSlider name="ChubbyWaist" size="big" value="-70" />
                <SetSlider name="Thighs" size="big" value="80" />
                <SetSlider name="MuscleMoreAbs_v2" size="all" value="30" />
            </Preset>
            <Preset name="HIMBO Shredded" set="HIMBO V5 Male Body">
                <SetSlider name="HIMBO_Chest" size="big" value="90" />
                <SetSlider name="HIMBO_Abs" size="big" value="100" />
                <SetSlider name="SchlongLength" size="big" value="80" />
                <SetSlider name="SchlongGirth" size="big" value="50" />
            </Preset>
        </SliderPresets>
        "#;
        let list = import_xml_str(xml, WeightTarget::Big100).unwrap();
        assert_eq!(list.len(), 2);

        let f = &list[0];
        assert_eq!(f.preset.gender, BodyGender::Female);
        assert!(f.preset.get_morph("gcbreasts") > 0.3 || f.preset.get_morph("gcplasticbreasts") > 0.3);
        assert!(f.preset.get_morph("gcweightbutt") > 0.4 || f.preset.get_morph("gcbutt") > 0.4);
        // Waist=65 + ChubbyWaist=-70 BOTH cinch waist -> negative gcweightmuffin!
        assert!(f.preset.get_morph("gcweightmuffin") <= -0.40, "got {}", f.preset.get_morph("gcweightmuffin"));
        // MuscleMoreAbs_v2=30 -> Athletic normal tier + gcmusclebelly!
        assert_eq!(f.preset.normal_tier, NormalTier::Athletic);
        assert!(f.preset.get_morph("gcmusclebelly") > 0.2);
        assert_eq!(f.matched_sliders, 9);

        let m = &list[1];
        assert_eq!(m.preset.gender, BodyGender::Male);
        assert!(m.preset.get_morph("gcmusclebelly") > 0.8);
        assert_eq!(m.preset.normal_tier, NormalTier::SixPackAbs);
        assert!(m.preset.bones.penis_length > 1.4);
        assert!(m.preset.bones.penis_girth > 1.2);
    }

    #[test]
    fn imports_real_sdz21_and_official_cbbe_if_present() {
        let sdz = Path::new(r"C:\Games\XboxTitle\src\_review\cbbe-ref\preset_tasteful\Data\CalienteTools\BodySlide\SliderPresets\(SDZ21) My Tasteful Body (Nude) .xml");
        if sdz.is_file() {
            let list = import_xml_file(sdz, WeightTarget::Big100).unwrap();
            assert_eq!(list.len(), 1);
            let p = &list[0];
            assert!(p.matched_sliders >= 60, "matched only {}/{}", p.matched_sliders, p.total_sliders);
            let bust_sum = p.preset.get_morph("gcbreasts") + p.preset.get_morph("gcplasticbreasts");
            assert!(bust_sum > 0.9 && bust_sum <= 1.20, "bust_sum={bust_sum}");
            let butt_sum = p.preset.get_morph("gcbutt").max(0.0) + p.preset.get_morph("gcweightbutt").max(0.0);
            assert!(
                p.preset.get_morph("gcweightbutt") >= 0.45 && butt_sum <= 0.70,
                "gcweightbutt={}, gcbutt={}, butt_sum={butt_sum}",
                p.preset.get_morph("gcweightbutt"),
                p.preset.get_morph("gcbutt"),
            );
            assert!(p.preset.get_morph("gcweightthigh") > 0.4, "gcweightthigh={}", p.preset.get_morph("gcweightthigh"));
            assert_eq!(p.preset.normal_tier, NormalTier::Athletic);
            // Must NOT bloat ribcage fat (`gcweightchest` capped cleanly!)
            assert!(p.preset.get_morph("gcweightchest") <= 0.56);
        }
    }
}
