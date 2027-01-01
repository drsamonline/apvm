//! Pure-Rust Android `resources.arsc` parser.
//! Resolves strings, colors, dimensions, file paths (layouts/drawables/mipmaps),
//! app labels, and launcher icons — including R8/resource-shrunk APKs and Android 12+ offset16/sparse tables.

use crate::axml::{parse_string_pool, AxmlError};
use std::collections::{BTreeSet, HashMap};

const RES_STRING_POOL_TYPE: u16 = 0x0001;
const RES_TABLE_TYPE: u16 = 0x0002;
const RES_TABLE_PACKAGE_TYPE: u16 = 0x0200;
const RES_TABLE_TYPE_TYPE: u16 = 0x0201;

const FLAG_SPARSE: u8 = 0x01;
const FLAG_OFFSET16: u8 = 0x02;

#[derive(Debug, Clone)]
pub enum ResValue {
    String(String),
    Reference(u32),
    Color(u32),
    Int(i32),
    Hex(u32),
    Bool(bool),
    Dimen(u32),
    Raw(u8, u32),
}

#[derive(Debug, Clone)]
pub struct ResourceVariant {
    pub density: u16,
    pub value: ResValue,
}

#[derive(Debug, Clone)]
pub struct ResourceEntry {
    pub id: u32,
    pub type_name: String,
    pub name: String,
    pub variants: Vec<ResourceVariant>,
}

#[derive(Debug, Clone, Default)]
pub struct ResourceTable {
    pub package_name: String,
    pub entries: HashMap<u32, ResourceEntry>,
}

#[inline]
fn r_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn r_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn decode_utf16_fixed(b: &[u8]) -> String {
    let mut units = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i + 2 <= b.len() {
        let u = u16::from_le_bytes([b[i], b[i + 1]]);
        if u == 0 {
            break;
        }
        units.push(u);
        i += 2;
    }
    String::from_utf16_lossy(&units)
}

fn decode_res_value(data_type: u8, data: u32, global_strings: &[String]) -> ResValue {
    match data_type {
        0x01 => ResValue::Reference(data),
        0x03 => global_strings
            .get(data as usize)
            .cloned()
            .map(ResValue::String)
            .unwrap_or(ResValue::Raw(data_type, data)),
        0x05 => ResValue::Dimen(data),
        0x10 => ResValue::Int(data as i32),
        0x11 => ResValue::Hex(data),
        0x12 => ResValue::Bool(data != 0),
        0x1c..=0x1f => ResValue::Color(data),
        _ => ResValue::Raw(data_type, data),
    }
}

fn parse_type_chunk(
    chunk: &[u8],
    header_size: usize,
    pkg_id: u32,
    type_strings: &[String],
    key_strings: &[String],
    global_strings: &[String],
    entries_map: &mut HashMap<u32, ResourceEntry>,
) {
    if header_size < 20 || chunk.len() < header_size {
        return;
    }
    let type_id = chunk[8] as u32;
    let flags = chunk[9];
    let entry_count = r_u32(chunk, 12).unwrap_or(0) as usize;
    let entries_start = r_u32(chunk, 16).unwrap_or(0) as usize;

    if type_id == 0 || entries_start > chunk.len() {
        return;
    }

    // Config density lives at offset 20 + 16 = 36 inside ResTable_config (if header is large enough)
    let density = if header_size >= 38 {
        r_u16(chunk, 36).unwrap_or(0)
    } else {
        0
    };

    let type_name = type_strings
        .get((type_id - 1) as usize)
        .cloned()
        .unwrap_or_else(|| format!("type{type_id}"));

    let offsets_base = header_size;
    let mut pairs: Vec<(u32, usize)> = Vec::new();

    if (flags & FLAG_SPARSE) != 0 {
        for i in 0..entry_count {
            let off = offsets_base + i * 4;
            if off + 4 > chunk.len() || off + 4 > entries_start {
                break;
            }
            let idx = r_u16(chunk, off).unwrap_or(0) as u32;
            let rel16 = r_u16(chunk, off + 2).unwrap_or(0) as usize;
            if rel16 != 0xFFFF {
                pairs.push((idx, entries_start + rel16 * 4));
            }
        }
    } else if (flags & FLAG_OFFSET16) != 0 {
        for i in 0..entry_count {
            let off = offsets_base + i * 2;
            if off + 2 > chunk.len() || off + 2 > entries_start {
                break;
            }
            let rel16 = r_u16(chunk, off).unwrap_or(0xFFFF) as usize;
            if rel16 != 0xFFFF {
                pairs.push((i as u32, entries_start + rel16 * 4));
            }
        }
    } else {
        for i in 0..entry_count {
            let off = offsets_base + i * 4;
            if off + 4 > chunk.len() || off + 4 > entries_start {
                break;
            }
            let rel = r_u32(chunk, off).unwrap_or(u32::MAX);
            if rel != u32::MAX {
                pairs.push((i as u32, entries_start + rel as usize));
            }
        }
    }

    for (entry_idx, e_off) in pairs {
        if e_off + 8 > chunk.len() {
            continue;
        }
        let e_size = r_u16(chunk, e_off).unwrap_or(0) as usize;
        let e_flags = r_u16(chunk, e_off + 2).unwrap_or(0);
        let key_idx = r_u32(chunk, e_off + 4).unwrap_or(u32::MAX) as usize;
        if e_size < 8 || (e_flags & 0x0001) != 0 {
            // Skip complex/bag entries (styles/arrays) for scalar table MVP
            continue;
        }
        let v_off = e_off + e_size;
        if v_off + 8 > chunk.len() {
            continue;
        }
        let data_type = chunk[v_off + 3];
        let data = r_u32(chunk, v_off + 4).unwrap_or(0);
        let res_id = (pkg_id << 24) | (type_id << 16) | entry_idx;
        let name = key_strings
            .get(key_idx)
            .cloned()
            .unwrap_or_else(|| format!("res_{entry_idx:x}"));
        let value = decode_res_value(data_type, data, global_strings);

        let entry = entries_map.entry(res_id).or_insert_with(|| ResourceEntry {
            id: res_id,
            type_name: type_name.clone(),
            name,
            variants: Vec::new(),
        });
        entry.variants.push(ResourceVariant { density, value });
    }
}

/// Parses an Android `resources.arsc` binary resource table.
pub fn parse_arsc(data: &[u8]) -> Result<ResourceTable, AxmlError> {
    if data.len() < 12 {
        return Err(AxmlError::Truncated);
    }
    let root_type = r_u16(data, 0).ok_or(AxmlError::Truncated)?;
    let root_header = r_u16(data, 2).ok_or(AxmlError::Truncated)? as usize;
    let total_size = r_u32(data, 4).ok_or(AxmlError::Truncated)? as usize;
    if root_type != RES_TABLE_TYPE || root_header < 12 {
        return Err(AxmlError::InvalidHeader);
    }

    let limit = total_size.min(data.len());
    let mut offset = root_header;
    let mut global_strings: Vec<String> = Vec::new();
    let mut table = ResourceTable::default();

    while offset + 8 <= limit {
        let chunk_type = r_u16(data, offset).ok_or(AxmlError::Truncated)?;
        let header_size = r_u16(data, offset + 2).ok_or(AxmlError::Truncated)? as usize;
        let chunk_size = r_u32(data, offset + 4).ok_or(AxmlError::Truncated)? as usize;
        if chunk_size < 8 || offset + chunk_size > limit {
            break;
        }
        let chunk = &data[offset..offset + chunk_size];

        match chunk_type {
            RES_STRING_POOL_TYPE => {
                if global_strings.is_empty() {
                    global_strings = parse_string_pool(chunk)?;
                }
            }
            RES_TABLE_PACKAGE_TYPE if header_size >= 288 && chunk.len() >= header_size => {
                    let pkg_id = r_u32(chunk, 8).unwrap_or(0x7F);
                    if table.package_name.is_empty() {
                        table.package_name = decode_utf16_fixed(&chunk[12..268]);
                    }
                    let type_strings_off = r_u32(chunk, 268).unwrap_or(0) as usize;
                    let key_strings_off = r_u32(chunk, 276).unwrap_or(0) as usize;

                    let type_strings = if type_strings_off > 0 && type_strings_off + 8 <= chunk.len() {
                        let ts_sz = r_u32(chunk, type_strings_off + 4).unwrap_or(0) as usize;
                        if type_strings_off + ts_sz <= chunk.len() {
                            parse_string_pool(&chunk[type_strings_off..type_strings_off + ts_sz])
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        }
                    } else {
                        Vec::new()
                    };

                    let key_strings = if key_strings_off > 0 && key_strings_off + 8 <= chunk.len() {
                        let ks_sz = r_u32(chunk, key_strings_off + 4).unwrap_or(0) as usize;
                        if key_strings_off + ks_sz <= chunk.len() {
                            parse_string_pool(&chunk[key_strings_off..key_strings_off + ks_sz])
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        }
                    } else {
                        Vec::new()
                    };

                    let mut sub_off = header_size;
                    while sub_off + 8 <= chunk.len() {
                        let st = r_u16(chunk, sub_off).unwrap_or(0);
                        let sh = r_u16(chunk, sub_off + 2).unwrap_or(0) as usize;
                        let ss = r_u32(chunk, sub_off + 4).unwrap_or(0) as usize;
                        if ss < 8 || sub_off + ss > chunk.len() {
                            break;
                        }
                        if st == RES_TABLE_TYPE_TYPE {
                            parse_type_chunk(
                                &chunk[sub_off..sub_off + ss],
                                sh,
                                pkg_id,
                                &type_strings,
                                &key_strings,
                                &global_strings,
                                &mut table.entries,
                            );
                        }
                        sub_off += ss;
                    }
            }
            _ => {}
        }

        offset += chunk_size;
    }

    Ok(table)
}

impl ResourceTable {
    /// Resolves a resource ID to a human-readable string annotation (e.g., `@string/app_name ("Foo")`).
    pub fn format_ref(&self, res_id: u32) -> Option<String> {
        let entry = self.entries.get(&res_id)?;
        let base = format!("@{}/{}", entry.type_name, entry.name);
        if entry.type_name == "id" {
            return Some(base);
        }
        if let Some(s) = self.resolve_string(res_id) {
            Some(format!("{base} ({s})"))
        } else if let Some(v) = entry.variants.first() {
            match &v.value {
                ResValue::Color(c) => Some(format!("{base} (#{c:08x})")),
                ResValue::Bool(b) => Some(format!("{base} ({b})")),
                ResValue::Int(i) => Some(format!("{base} ({i})")),
                _ => Some(base),
            }
        } else {
            Some(base)
        }
    }

    /// Resolves a resource ID to its string/file-path value, following reference chains.
    pub fn resolve_string(&self, mut res_id: u32) -> Option<String> {
        for _ in 0..8 {
            let entry = self.entries.get(&res_id)?;
            let best = entry.variants.first()?;
            match &best.value {
                ResValue::String(s) => return Some(s.clone()),
                ResValue::Reference(next) => res_id = *next,
                _ => return None,
            }
        }
        None
    }

    /// Returns all unique `(layout_name, apk_path)` pairs for `layout` resources (works even if R8 renamed files).
    pub fn layout_files(&self) -> Vec<(String, String)> {
        let mut set = BTreeSet::new();
        for entry in self.entries.values() {
            if entry.type_name == "layout" {
                for v in &entry.variants {
                    if let ResValue::String(path) = &v.value {
                        if path.ends_with(".xml") {
                            set.insert((entry.name.clone(), path.clone()));
                            break;
                        }
                    }
                }
            }
        }
        set.into_iter().collect()
    }

    /// Picks the best raster icon path (`.png` or `.webp`, highest density) for a given icon resource ID.
    pub fn resolve_icon_path(&self, mut res_id: u32) -> Option<String> {
        for _ in 0..6 {
            let entry = self.entries.get(&res_id)?;
            let mut best_raster: Option<(u16, String)> = None;
            let mut fallback_xml_ref: Option<String> = None;
            let mut next_ref: Option<u32> = None;

            for v in &entry.variants {
                match &v.value {
                    ResValue::String(p) => {
                        let lower = p.to_ascii_lowercase();
                        if lower.ends_with(".png") || lower.ends_with(".webp") {
                            let is_better = match &best_raster {
                                None => true,
                                Some((d, _)) => v.density >= *d,
                            };
                            if is_better {
                                best_raster = Some((v.density, p.clone()));
                            }
                        } else if lower.ends_with(".xml") && fallback_xml_ref.is_none() {
                            fallback_xml_ref = Some(p.clone());
                        }
                    }
                    ResValue::Reference(r) => {
                        next_ref = Some(*r);
                    }
                    _ => {}
                }
            }

            if let Some((_, p)) = best_raster {
                return Some(p);
            }
            if let Some(next) = next_ref {
                res_id = next;
                continue;
            }
            return fallback_xml_ref;
        }
        None
    }

    /// Finds counts per resource type (e.g., `string`, `layout`, `drawable`).
    pub fn type_counts(&self) -> Vec<(String, usize)> {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for e in self.entries.values() {
            *counts.entry(e.type_name.as_str()).or_insert(0) += 1;
        }
        let mut out: Vec<(String, usize)> = counts
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out
    }
}
