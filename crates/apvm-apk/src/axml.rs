//! Minimal, bounds-checked Android Binary XML (AXML) parser.
//! Supports string pools (UTF-8 and UTF-16LE), resource ID maps, and element/attribute decoding.

use std::fmt;

const RES_XML_TYPE: u16 = 0x0003;
const RES_STRING_POOL_TYPE: u16 = 0x0001;
const RES_XML_RESOURCE_MAP_TYPE: u16 = 0x0180;
const RES_XML_START_ELEMENT_TYPE: u16 = 0x0102;
const RES_XML_END_ELEMENT_TYPE: u16 = 0x0103;

const SORTED_FLAG_UTF8: u32 = 1 << 8;

#[derive(Debug, Clone)]
pub enum AxmlError {
    Truncated,
    InvalidHeader,
    InvalidStringPool,
}

impl fmt::Display for AxmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AxmlError::Truncated => write!(f, "AXML data truncated"),
            AxmlError::InvalidHeader => write!(f, "invalid AXML chunk header"),
            AxmlError::InvalidStringPool => write!(f, "invalid AXML string pool"),
        }
    }
}

impl std::error::Error for AxmlError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttrValue {
    String(String),
    Int(i32),
    Hex(u32),
    Bool(bool),
    Reference(u32),
    Raw(u8, u32),
}

impl AttrValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            AttrValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_u32(&self) -> Option<u32> {
        match self {
            AttrValue::Int(v) if *v >= 0 => Some(*v as u32),
            AttrValue::Hex(v) | AttrValue::Reference(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            AttrValue::Bool(b) => Some(*b),
            AttrValue::Int(v) => Some(*v != 0),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct XmlAttr {
    pub name: String,
    pub res_id: Option<u32>,
    pub raw_value: Option<String>,
    pub value: AttrValue,
}

#[derive(Debug, Clone)]
pub struct XmlElement {
    pub name: String,
    pub attrs: Vec<XmlAttr>,
    pub children: Vec<XmlElement>,
}

impl XmlElement {
    pub fn attr(&self, name: &str) -> Option<&XmlAttr> {
        self.attrs.iter().find(|a| a.name == name)
    }

    pub fn attr_str(&self, name: &str) -> Option<&str> {
        let a = self.attr(name)?;
        a.value.as_str().or(a.raw_value.as_deref())
    }

    pub fn attr_u32(&self, name: &str) -> Option<u32> {
        self.attr(name)?.value.as_u32()
    }

    pub fn attr_bool(&self, name: &str) -> Option<bool> {
        self.attr(name)?.value.as_bool()
    }

    /// Formats the element tree as readable XML, optionally annotating `@res` references using `arsc`.
    pub fn to_pretty_xml(&self, arsc: Option<&crate::arsc::ResourceTable>, indent: usize) -> String {
        let mut out = String::new();
        self.write_xml(&mut out, arsc, indent);
        out
    }

    fn write_xml(
        &self,
        out: &mut String,
        arsc: Option<&crate::arsc::ResourceTable>,
        indent: usize,
    ) {
        let pad = "  ".repeat(indent);
        out.push_str(&pad);
        out.push('<');
        out.push_str(&self.name);

        for a in &self.attrs {
            out.push(' ');
            out.push_str(&a.name);
            out.push_str("=\"");
            let val_str = match &a.value {
                AttrValue::String(s) => s.clone(),
                AttrValue::Int(v) => v.to_string(),
                AttrValue::Hex(v) => format!("0x{v:x}"),
                AttrValue::Bool(b) => b.to_string(),
                AttrValue::Reference(id) => {
                    if let Some(table) = arsc {
                        if let Some(resolved) = table.format_ref(*id) {
                            resolved
                        } else {
                            format!("@0x{id:08x}")
                        }
                    } else {
                        format!("@0x{id:08x}")
                    }
                }
                AttrValue::Raw(t, v) => {
                    if let Some(raw) = &a.raw_value {
                        raw.clone()
                    } else {
                        format!("type:0x{t:02x}=0x{v:x}")
                    }
                }
            };
            out.push_str(&val_str);
            out.push('"');
        }

        if self.children.is_empty() {
            out.push_str(" />\n");
        } else {
            out.push_str(">\n");
            for child in &self.children {
                child.write_xml(out, arsc, indent + 1);
            }
            out.push_str(&pad);
            out.push_str("</");
            out.push_str(&self.name);
            out.push_str(">\n");
        }
    }
}

#[inline]
fn read_u16(buf: &[u8], off: usize) -> Option<u16> {
    let b = buf.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

#[inline]
fn read_u32(buf: &[u8], off: usize) -> Option<u32> {
    let b = buf.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_utf8_len(buf: &[u8], pos: &mut usize) -> Option<usize> {
    let b0 = *buf.get(*pos)?;
    *pos += 1;
    if (b0 & 0x80) != 0 {
        let b1 = *buf.get(*pos)?;
        *pos += 1;
        Some((((b0 & 0x7F) as usize) << 8) | (b1 as usize))
    } else {
        Some(b0 as usize)
    }
}

fn read_utf16_len(buf: &[u8], pos: &mut usize) -> Option<usize> {
    let u0 = read_u16(buf, *pos)?;
    *pos += 2;
    if (u0 & 0x8000) != 0 {
        let u1 = read_u16(buf, *pos)?;
        *pos += 2;
        Some((((u0 & 0x7FFF) as usize) << 16) | (u1 as usize))
    } else {
        Some(u0 as usize)
    }
}

pub(crate) fn parse_string_pool(chunk: &[u8]) -> Result<Vec<String>, AxmlError> {
    let header_size = read_u16(chunk, 2).ok_or(AxmlError::Truncated)? as usize;
    let string_count = read_u32(chunk, 8).ok_or(AxmlError::Truncated)? as usize;
    let flags = read_u32(chunk, 16).ok_or(AxmlError::Truncated)?;
    let strings_start = read_u32(chunk, 20).ok_or(AxmlError::Truncated)? as usize;

    if header_size < 28 || strings_start > chunk.len() {
        return Err(AxmlError::InvalidStringPool);
    }

    // Cap string count defensively against corrupt headers.
    let offsets_end = header_size
        .checked_add(string_count.checked_mul(4).ok_or(AxmlError::InvalidStringPool)?)
        .ok_or(AxmlError::InvalidStringPool)?;
    if offsets_end > chunk.len() {
        return Err(AxmlError::InvalidStringPool);
    }

    let is_utf8 = (flags & SORTED_FLAG_UTF8) != 0;
    let mut out = Vec::with_capacity(string_count);

    for i in 0..string_count {
        let rel = read_u32(chunk, header_size + i * 4).ok_or(AxmlError::Truncated)? as usize;
        let mut pos = match strings_start.checked_add(rel) {
            Some(p) if p < chunk.len() => p,
            _ => {
                out.push(String::new());
                continue;
            }
        };

        if is_utf8 {
            // UTF-8 pool entry: utf16len, utf8len, bytes..., NUL
            let _utf16_len = match read_utf8_len(chunk, &mut pos) {
                Some(v) => v,
                None => {
                    out.push(String::new());
                    continue;
                }
            };
            let byte_len = match read_utf8_len(chunk, &mut pos) {
                Some(v) => v,
                None => {
                    out.push(String::new());
                    continue;
                }
            };
            let end = pos.saturating_add(byte_len).min(chunk.len());
            out.push(String::from_utf8_lossy(&chunk[pos..end]).into_owned());
        } else {
            // UTF-16LE pool entry: utf16len, u16 code units..., NUL
            let u16_len = match read_utf16_len(chunk, &mut pos) {
                Some(v) => v,
                None => {
                    out.push(String::new());
                    continue;
                }
            };
            let mut units = Vec::with_capacity(u16_len.min(chunk.len().saturating_sub(pos) / 2));
            for _ in 0..u16_len {
                match read_u16(chunk, pos) {
                    Some(u) => {
                        units.push(u);
                        pos += 2;
                    }
                    None => break,
                }
            }
            out.push(String::from_utf16_lossy(&units));
        }
    }

    Ok(out)
}

fn decode_value(data_type: u8, data: u32, strings: &[String]) -> AttrValue {
    match data_type {
        0x01 => AttrValue::Reference(data),
        0x03 => strings
            .get(data as usize)
            .cloned()
            .map(AttrValue::String)
            .unwrap_or(AttrValue::Raw(data_type, data)),
        0x10 => AttrValue::Int(data as i32),
        0x11 => AttrValue::Hex(data),
        0x12 => AttrValue::Bool(data != 0),
        _ => AttrValue::Raw(data_type, data),
    }
}

/// Parses an Android binary XML buffer (e.g., `AndroidManifest.xml`) into its root `XmlElement`.
pub fn parse_axml(data: &[u8]) -> Result<XmlElement, AxmlError> {
    if data.len() < 8 {
        return Err(AxmlError::Truncated);
    }
    let root_type = read_u16(data, 0).ok_or(AxmlError::Truncated)?;
    let root_header = read_u16(data, 2).ok_or(AxmlError::Truncated)? as usize;
    let total_size = read_u32(data, 4).ok_or(AxmlError::Truncated)? as usize;
    if root_type != RES_XML_TYPE || root_header < 8 {
        return Err(AxmlError::InvalidHeader);
    }
    let limit = total_size.min(data.len());
    let mut offset = root_header;

    let mut strings: Vec<String> = Vec::new();
    let mut res_map: Vec<u32> = Vec::new();
    let mut stack: Vec<XmlElement> = Vec::new();
    let mut root: Option<XmlElement> = None;

    while offset + 8 <= limit {
        let chunk_type = read_u16(data, offset).ok_or(AxmlError::Truncated)?;
        let header_size = read_u16(data, offset + 2).ok_or(AxmlError::Truncated)? as usize;
        let chunk_size = read_u32(data, offset + 4).ok_or(AxmlError::Truncated)? as usize;

        if chunk_size < 8 || offset + chunk_size > limit {
            break;
        }
        let chunk = &data[offset..offset + chunk_size];

        match chunk_type {
            RES_STRING_POOL_TYPE => {
                strings = parse_string_pool(chunk)?;
            }
            RES_XML_RESOURCE_MAP_TYPE => {
                let mut p = header_size;
                while p + 4 <= chunk.len() {
                    if let Some(id) = read_u32(chunk, p) {
                        res_map.push(id);
                    }
                    p += 4;
                }
            }
            RES_XML_START_ELEMENT_TYPE => {
                if chunk.len() >= 36 && header_size >= 16 {
                    let name_idx = read_u32(chunk, 20).unwrap_or(u32::MAX) as usize;
                    let attr_start = read_u16(chunk, 24).unwrap_or(20) as usize;
                    let attr_size = read_u16(chunk, 26).unwrap_or(20) as usize;
                    let attr_count = read_u16(chunk, 28).unwrap_or(0) as usize;

                    let elem_name = strings.get(name_idx).cloned().unwrap_or_default();
                    let mut attrs = Vec::with_capacity(attr_count);

                    let attr_base = header_size.saturating_add(attr_start);
                    if attr_size >= 20 {
                        for i in 0..attr_count {
                            let a_off = attr_base.saturating_add(i * attr_size);
                            if a_off + 20 > chunk.len() {
                                break;
                            }
                            let a_name_idx = read_u32(chunk, a_off + 4).unwrap_or(u32::MAX) as usize;
                            let raw_idx = read_u32(chunk, a_off + 8).unwrap_or(u32::MAX);
                            let val_type = chunk[a_off + 15];
                            let val_data = read_u32(chunk, a_off + 16).unwrap_or(0);

                            let name = strings.get(a_name_idx).cloned().unwrap_or_default();
                            let raw_value = if raw_idx != u32::MAX {
                                strings.get(raw_idx as usize).cloned()
                            } else {
                                None
                            };
                            let value = decode_value(val_type, val_data, &strings);
                            let res_id = res_map.get(a_name_idx).copied();
                            attrs.push(XmlAttr {
                                name,
                                res_id,
                                raw_value,
                                value,
                            });
                        }
                    }

                    stack.push(XmlElement {
                        name: elem_name,
                        attrs,
                        children: Vec::new(),
                    });
                }
            }
            RES_XML_END_ELEMENT_TYPE => {
                if let Some(elem) = stack.pop() {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(elem);
                    } else {
                        root = Some(elem);
                    }
                }
            }
            _ => {}
        }

        offset += chunk_size;
    }

    // Close any unclosed element defensively.
    while let Some(elem) = stack.pop() {
        if let Some(parent) = stack.last_mut() {
            parent.children.push(elem);
        } else {
            root = Some(elem);
        }
    }

    root.ok_or(AxmlError::InvalidHeader)
}
