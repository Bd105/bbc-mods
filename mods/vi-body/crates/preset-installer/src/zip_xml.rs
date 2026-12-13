//! Lightweight, zero-extra-crate ZIP archive reader for Nexus Mods BodySlide `.zip` packages.
//!
//! Extracts `.xml` (Skyrim CBBE / 3BA / BHUNP / UNP / OBody presets, skipping `fomod/` metadata)
//! and `.json` (VI Body preset files) using standard ZIP central directory parsing + `flate2`
//! raw deflate (`method 0` Stored and `method 8` Deflate).

use std::fs;
use std::io::Read;
use std::path::Path;

use flate2::read::DeflateDecoder;

#[derive(Clone, Debug)]
pub struct ArchiveEntryText {
    #[allow(dead_code)]
    pub entry_name: String,
    pub text: String,
}

const SIG_EOCD: u32 = 0x0605_4B50;
const SIG_CD: u32 = 0x0201_4B50;
const SIG_LFH: u32 = 0x0403_4B50;

#[inline]
fn rd_u16(buf: &[u8], off: usize) -> Option<u16> {
    let s = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn rd_u32(buf: &[u8], off: usize) -> Option<u32> {
    let s = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Returns `true` if a ZIP entry path looks like a FOMOD installer manifest rather than a preset.
pub fn is_fomod_xml(entry_name: &str) -> bool {
    let lower = entry_name.replace('\\', "/").to_ascii_lowercase();
    lower.contains("/fomod/")
        || lower.starts_with("fomod/")
        || lower.ends_with("/moduleconfig.xml")
        || lower == "moduleconfig.xml"
        || lower.ends_with("/info.xml")
        || lower == "info.xml"
}

/// Extracts all `.xml` (excluding `fomod/`) and `.json` text entries from a `.zip` file on disk.
pub fn extract_preset_texts_from_zip(path: &Path) -> Result<(Vec<ArchiveEntryText>, Vec<ArchiveEntryText>), String> {
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    extract_preset_texts_from_zip_bytes(&bytes)
}

pub fn extract_preset_texts_from_zip_bytes(
    data: &[u8],
) -> Result<(Vec<ArchiveEntryText>, Vec<ArchiveEntryText>), String> {
    if data.len() < 22 {
        return Err("File is too small to be a valid .zip archive.".into());
    }

    // Locate End-Of-Central-Directory record within the trailing 65557 bytes.
    let min_start = data.len().saturating_sub(65_557);
    let mut eocd_off = None;
    for pos in (min_start..=data.len() - 22).rev() {
        if rd_u32(data, pos) == Some(SIG_EOCD) {
            let comment_len = rd_u16(data, pos + 20).unwrap_or(0) as usize;
            if pos + 22 + comment_len == data.len() {
                eocd_off = Some(pos);
                break;
            }
        }
    }
    let eocd = eocd_off.ok_or_else(|| "Not a valid .zip archive (missing EOCD signature).".to_string())?;
    let total_entries = rd_u16(data, eocd + 10).unwrap_or(0) as usize;
    let cd_size = rd_u32(data, eocd + 12).unwrap_or(0) as usize;
    let cd_offset = rd_u32(data, eocd + 16).unwrap_or(0) as usize;

    if cd_offset.checked_add(cd_size).is_none_or(|end| end > data.len()) {
        return Err("Corrupt .zip central directory bounds.".into());
    }

    let mut xmls = Vec::new();
    let mut jsons = Vec::new();
    let mut cur = cd_offset;
    let cd_end = cd_offset + cd_size;

    for _ in 0..total_entries {
        if cur + 46 > cd_end || rd_u32(data, cur) != Some(SIG_CD) {
            break;
        }
        let method = rd_u16(data, cur + 10).unwrap_or(0);
        let comp_size = rd_u32(data, cur + 20).unwrap_or(0) as usize;
        let uncomp_size = rd_u32(data, cur + 24).unwrap_or(0) as usize;
        let name_len = rd_u16(data, cur + 28).unwrap_or(0) as usize;
        let extra_len = rd_u16(data, cur + 30).unwrap_or(0) as usize;
        let comment_len = rd_u16(data, cur + 32).unwrap_or(0) as usize;
        let lfh_off = rd_u32(data, cur + 42).unwrap_or(0) as usize;

        let name_start = cur + 46;
        let Some(name_bytes) = data.get(name_start..name_start + name_len) else {
            break;
        };
        let entry_name = String::from_utf8_lossy(name_bytes).into_owned();
        cur = name_start + name_len + extra_len + comment_len;

        if entry_name.ends_with('/') || entry_name.ends_with('\\') {
            continue;
        }
        let lower = entry_name.to_ascii_lowercase();
        let is_xml = lower.ends_with(".xml") && !is_fomod_xml(&entry_name);
        let is_json = lower.ends_with(".json");
        if !is_xml && !is_json {
            continue;
        }
        // Guard against zip bombs (a BodySlide XML/JSON preset is typically a few KB).
        if uncomp_size > 16 * 1024 * 1024 || comp_size > 16 * 1024 * 1024 {
            continue;
        }
        if lfh_off + 30 > data.len() || rd_u32(data, lfh_off) != Some(SIG_LFH) {
            continue;
        }
        let lfh_name_len = rd_u16(data, lfh_off + 26).unwrap_or(0) as usize;
        let lfh_extra_len = rd_u16(data, lfh_off + 28).unwrap_or(0) as usize;
        let payload_start = lfh_off + 30 + lfh_name_len + lfh_extra_len;
        let Some(payload) = data.get(payload_start..payload_start + comp_size) else {
            continue;
        };

        let raw_bytes = match method {
            0 => payload.to_vec(),
            8 => {
                let mut dec = DeflateDecoder::new(payload);
                let mut out = Vec::with_capacity(uncomp_size.min(1024 * 1024));
                if dec.read_to_end(&mut out).is_err() {
                    continue;
                }
                out
            }
            _ => continue,
        };

        let text = decode_text_bytes(&raw_bytes);
        let item = ArchiveEntryText { entry_name, text };
        if is_xml {
            xmls.push(item);
        } else {
            jsons.push(item);
        }
    }

    Ok((xmls, jsons))
}

/// Decodes UTF-8 (with optional BOM) or UTF-16LE/BE XML files (common in older Skyrim presets).
pub fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    let slice = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(slice).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write;

    fn make_test_zip(entries: &[(&str, &[u8], u16)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, content, method) in entries {
            let lfh_off = out.len() as u32;
            let payload = if method == 8 {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(content).unwrap();
                enc.finish().unwrap()
            } else {
                content.to_vec()
            };
            // Local file header
            out.extend_from_slice(&SIG_LFH.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes()); // version
            out.extend_from_slice(&0u16.to_le_bytes()); // flags
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // time
            out.extend_from_slice(&0u16.to_le_bytes()); // date
            out.extend_from_slice(&0u32.to_le_bytes()); // crc
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&(content.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&payload);

            // Central directory header
            cd.extend_from_slice(&SIG_CD.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(content.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&lfh_off.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        let cd_len = cd.len() as u32;
        out.extend_from_slice(&cd);

        // EOCD
        out.extend_from_slice(&SIG_EOCD.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_len.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn extracts_store_and_deflate_and_skips_fomod() {
        let xml = b"<SliderPresets><Preset name=\"Test\" set=\"CBBE Body\"><SetSlider name=\"Breasts\" size=\"big\" value=\"80\"/></Preset></SliderPresets>";
        let fomod = b"<config><moduleName>FOMOD</moduleName></config>";
        let zip = make_test_zip(&[
            ("fomod/ModuleConfig.xml", fomod, 0),
            ("CalienteTools/BodySlide/SliderPresets/TestStored.xml", xml, 0),
            ("CalienteTools/BodySlide/SliderPresets/TestDeflate.xml", xml, 8),
        ]);
        let (xmls, jsons) = extract_preset_texts_from_zip_bytes(&zip).unwrap();
        assert_eq!(xmls.len(), 2);
        assert!(jsons.is_empty());
        assert!(xmls[0].text.contains("Test"));
        assert!(xmls[1].text.contains("Test"));
    }
}
