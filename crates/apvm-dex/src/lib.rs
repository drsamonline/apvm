//! Pure-Rust Dalvik Executable (DEX) parser and bytecode disassembler.
//! Supports DEX versions 035..041, ULEB128/SLEB128 class data, and resolved disassembly.

use std::fmt;

#[derive(Debug, Clone)]
pub enum DexError {
    Truncated,
    BadMagic,
    BadEndian,
    UnsupportedSize,
}

impl fmt::Display for DexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DexError::Truncated => write!(f, "DEX file truncated"),
            DexError::BadMagic => write!(f, "invalid DEX magic header"),
            DexError::BadEndian => write!(f, "unsupported DEX endian tag"),
            DexError::UnsupportedSize => write!(f, "invalid DEX table bounds"),
        }
    }
}

impl std::error::Error for DexError {}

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

#[inline]
fn r_uleb128(b: &[u8], pos: &mut usize) -> Option<u32> {
    let mut result = 0u32;
    let mut shift = 0u32;
    for _ in 0..5 {
        let byte = *b.get(*pos)?;
        *pos += 1;
        result |= ((byte & 0x7F) as u32) << shift;
        if (byte & 0x80) == 0 {
            return Some(result);
        }
        shift += 7;
    }
    Some(result)
}

#[derive(Debug, Clone)]
pub struct DexHeader {
    pub version: String,
    pub checksum: u32,
    pub file_size: u32,
    pub string_ids_size: u32,
    pub string_ids_off: u32,
    pub type_ids_size: u32,
    pub type_ids_off: u32,
    pub proto_ids_size: u32,
    pub proto_ids_off: u32,
    pub field_ids_size: u32,
    pub field_ids_off: u32,
    pub method_ids_size: u32,
    pub method_ids_off: u32,
    pub class_defs_size: u32,
    pub class_defs_off: u32,
}

#[derive(Debug, Clone)]
pub struct MethodRef {
    pub class_desc: String,
    pub name: String,
    pub proto: String,
}

#[derive(Debug, Clone)]
pub struct FieldRef {
    pub class_desc: String,
    pub field_type: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct EncodedMethod {
    pub method_idx: u32,
    pub access_flags: u32,
    pub code_off: u32,
}

#[derive(Debug, Clone)]
pub struct ClassDef {
    pub descriptor: String,
    pub superclass: Option<String>,
    pub access_flags: u32,
    pub class_data_off: u32,
}

#[inline]
fn r_sleb128(b: &[u8], pos: &mut usize) -> Option<i32> {
    let mut result = 0i32;
    let mut shift = 0u32;
    for _ in 0..5 {
        let byte = *b.get(*pos)?;
        *pos += 1;
        result |= ((byte & 0x7F) as i32) << shift;
        shift += 7;
        if (byte & 0x80) == 0 {
            if shift < 32 && (byte & 0x40) != 0 {
                result |= !0 << shift;
            }
            return Some(result);
        }
    }
    Some(result)
}

#[derive(Debug, Clone)]
pub struct CatchHandler {
    /// `None` denotes a catch-all (`finally` / `catch (...)`) handler.
    pub type_desc: Option<String>,
    pub addr: u32,
}

#[derive(Debug, Clone)]
pub struct TryBlock {
    pub start_addr: u32,
    pub insn_count: u16,
    pub handlers: Vec<CatchHandler>,
}

#[derive(Debug, Clone)]
pub struct CodeItem {
    pub registers_size: u16,
    pub ins_size: u16,
    pub outs_size: u16,
    pub tries_size: u16,
    pub insns: Vec<u16>,
    pub tries: Vec<TryBlock>,
}

#[derive(Debug, Clone)]
pub struct DexFile {
    pub header: DexHeader,
    pub strings: Vec<String>,
    pub types: Vec<String>,
    pub protos: Vec<String>,
    pub fields: Vec<FieldRef>,
    pub methods: Vec<MethodRef>,
    pub classes: Vec<ClassDef>,
    raw: Vec<u8>,
}

fn read_mutf8_string(data: &[u8], off: usize) -> String {
    let mut pos = off;
    let Some(_utf16_len) = r_uleb128(data, &mut pos) else {
        return String::new();
    };
    let start = pos;
    while pos < data.len() && data[pos] != 0 {
        pos += 1;
    }
    String::from_utf8_lossy(&data[start..pos]).into_owned()
}

impl DexFile {
    /// Parses raw bytes of a `classes*.dex` file.
    pub fn parse(raw: Vec<u8>) -> Result<Self, DexError> {
        if raw.len() < 112 {
            return Err(DexError::Truncated);
        }
        if &raw[0..4] != b"dex\n" || raw[7] != 0 {
            return Err(DexError::BadMagic);
        }
        let version = String::from_utf8_lossy(&raw[4..7]).into_owned();
        let checksum = r_u32(&raw, 8).ok_or(DexError::Truncated)?;
        let file_size = r_u32(&raw, 32).ok_or(DexError::Truncated)?;
        let endian_tag = r_u32(&raw, 40).ok_or(DexError::Truncated)?;
        if endian_tag != 0x1234_5678 {
            return Err(DexError::BadEndian);
        }

        let header = DexHeader {
            version,
            checksum,
            file_size,
            string_ids_size: r_u32(&raw, 56).ok_or(DexError::Truncated)?,
            string_ids_off: r_u32(&raw, 60).ok_or(DexError::Truncated)?,
            type_ids_size: r_u32(&raw, 64).ok_or(DexError::Truncated)?,
            type_ids_off: r_u32(&raw, 68).ok_or(DexError::Truncated)?,
            proto_ids_size: r_u32(&raw, 72).ok_or(DexError::Truncated)?,
            proto_ids_off: r_u32(&raw, 76).ok_or(DexError::Truncated)?,
            field_ids_size: r_u32(&raw, 80).ok_or(DexError::Truncated)?,
            field_ids_off: r_u32(&raw, 84).ok_or(DexError::Truncated)?,
            method_ids_size: r_u32(&raw, 88).ok_or(DexError::Truncated)?,
            method_ids_off: r_u32(&raw, 92).ok_or(DexError::Truncated)?,
            class_defs_size: r_u32(&raw, 96).ok_or(DexError::Truncated)?,
            class_defs_off: r_u32(&raw, 100).ok_or(DexError::Truncated)?,
        };

        // Strings
        let mut strings = Vec::with_capacity(header.string_ids_size as usize);
        let s_base = header.string_ids_off as usize;
        for i in 0..header.string_ids_size as usize {
            let off = s_base.checked_add(i * 4).ok_or(DexError::UnsupportedSize)?;
            let data_off = r_u32(&raw, off).ok_or(DexError::Truncated)? as usize;
            strings.push(read_mutf8_string(&raw, data_off));
        }

        // Types
        let mut types = Vec::with_capacity(header.type_ids_size as usize);
        let t_base = header.type_ids_off as usize;
        for i in 0..header.type_ids_size as usize {
            let off = t_base.checked_add(i * 4).ok_or(DexError::UnsupportedSize)?;
            let desc_idx = r_u32(&raw, off).ok_or(DexError::Truncated)? as usize;
            types.push(strings.get(desc_idx).cloned().unwrap_or_default());
        }

        // Protos
        let mut protos = Vec::with_capacity(header.proto_ids_size as usize);
        let p_base = header.proto_ids_off as usize;
        for i in 0..header.proto_ids_size as usize {
            let off = p_base.checked_add(i * 12).ok_or(DexError::UnsupportedSize)?;
            let ret_idx = r_u32(&raw, off + 4).ok_or(DexError::Truncated)? as usize;
            let params_off = r_u32(&raw, off + 8).ok_or(DexError::Truncated)? as usize;
            let mut params = String::new();
            if params_off != 0 {
                if let Some(count) = r_u32(&raw, params_off) {
                    for j in 0..count as usize {
                        if let Some(tidx) = r_u16(&raw, params_off + 4 + j * 2) {
                            if let Some(t) = types.get(tidx as usize) {
                                params.push_str(t);
                            }
                        }
                    }
                }
            }
            let ret = types.get(ret_idx).map(String::as_str).unwrap_or("V");
            protos.push(format!("({params}){ret}"));
        }

        // Fields
        let mut fields = Vec::with_capacity(header.field_ids_size as usize);
        let f_base = header.field_ids_off as usize;
        for i in 0..header.field_ids_size as usize {
            let off = f_base.checked_add(i * 8).ok_or(DexError::UnsupportedSize)?;
            let class_idx = r_u16(&raw, off).ok_or(DexError::Truncated)? as usize;
            let type_idx = r_u16(&raw, off + 2).ok_or(DexError::Truncated)? as usize;
            let name_idx = r_u32(&raw, off + 4).ok_or(DexError::Truncated)? as usize;
            fields.push(FieldRef {
                class_desc: types.get(class_idx).cloned().unwrap_or_default(),
                field_type: types.get(type_idx).cloned().unwrap_or_default(),
                name: strings.get(name_idx).cloned().unwrap_or_default(),
            });
        }

        // Methods
        let mut methods = Vec::with_capacity(header.method_ids_size as usize);
        let m_base = header.method_ids_off as usize;
        for i in 0..header.method_ids_size as usize {
            let off = m_base.checked_add(i * 8).ok_or(DexError::UnsupportedSize)?;
            let class_idx = r_u16(&raw, off).ok_or(DexError::Truncated)? as usize;
            let proto_idx = r_u16(&raw, off + 2).ok_or(DexError::Truncated)? as usize;
            let name_idx = r_u32(&raw, off + 4).ok_or(DexError::Truncated)? as usize;
            methods.push(MethodRef {
                class_desc: types.get(class_idx).cloned().unwrap_or_default(),
                name: strings.get(name_idx).cloned().unwrap_or_default(),
                proto: protos.get(proto_idx).cloned().unwrap_or_default(),
            });
        }

        // Class definitions
        let mut classes = Vec::with_capacity(header.class_defs_size as usize);
        let c_base = header.class_defs_off as usize;
        for i in 0..header.class_defs_size as usize {
            let off = c_base.checked_add(i * 32).ok_or(DexError::UnsupportedSize)?;
            let class_idx = r_u32(&raw, off).ok_or(DexError::Truncated)? as usize;
            let access_flags = r_u32(&raw, off + 4).ok_or(DexError::Truncated)?;
            let super_idx = r_u32(&raw, off + 8).ok_or(DexError::Truncated)?;
            let class_data_off = r_u32(&raw, off + 24).ok_or(DexError::Truncated)?;
            let superclass = if super_idx == u32::MAX {
                None
            } else {
                types.get(super_idx as usize).cloned()
            };
            classes.push(ClassDef {
                descriptor: types.get(class_idx).cloned().unwrap_or_default(),
                superclass,
                access_flags,
                class_data_off,
            });
        }

        Ok(Self {
            header,
            strings,
            types,
            protos,
            fields,
            methods,
            classes,
            raw,
        })
    }

    /// Reads direct + virtual methods of a class definition.
    pub fn class_methods(&self, class: &ClassDef) -> Vec<(bool, EncodedMethod)> {
        let mut out = Vec::new();
        if class.class_data_off == 0 {
            return out;
        }
        let mut pos = class.class_data_off as usize;
        let Some(static_fields) = r_uleb128(&self.raw, &mut pos) else {
            return out;
        };
        let Some(instance_fields) = r_uleb128(&self.raw, &mut pos) else {
            return out;
        };
        let Some(direct_methods) = r_uleb128(&self.raw, &mut pos) else {
            return out;
        };
        let Some(virtual_methods) = r_uleb128(&self.raw, &mut pos) else {
            return out;
        };

        // Skip field entries (each: field_idx_diff, access_flags)
        for _ in 0..(static_fields + instance_fields) {
            let _ = r_uleb128(&self.raw, &mut pos);
            let _ = r_uleb128(&self.raw, &mut pos);
        }

        for (count, is_virtual) in [(direct_methods, false), (virtual_methods, true)] {
            let mut idx = 0u32;
            for _ in 0..count {
                let Some(diff) = r_uleb128(&self.raw, &mut pos) else {
                    break;
                };
                let Some(access_flags) = r_uleb128(&self.raw, &mut pos) else {
                    break;
                };
                let Some(code_off) = r_uleb128(&self.raw, &mut pos) else {
                    break;
                };
                idx = idx.wrapping_add(diff);
                out.push((
                    is_virtual,
                    EncodedMethod {
                        method_idx: idx,
                        access_flags,
                        code_off,
                    },
                ));
            }
        }
        out
    }

    /// Reads the `code_item` instruction array and `try_item` catch handlers for an encoded method.
    pub fn method_code(&self, m: &EncodedMethod) -> Option<CodeItem> {
        if m.code_off == 0 {
            return None;
        }
        let off = m.code_off as usize;
        let registers_size = r_u16(&self.raw, off)?;
        let ins_size = r_u16(&self.raw, off + 2)?;
        let outs_size = r_u16(&self.raw, off + 4)?;
        let tries_size = r_u16(&self.raw, off + 6)?;
        let insns_size = r_u32(&self.raw, off + 12)? as usize;

        let mut insns = Vec::with_capacity(insns_size);
        let base = off + 16;
        for i in 0..insns_size {
            insns.push(r_u16(&self.raw, base + i * 2)?);
        }

        let mut tries = Vec::new();
        if tries_size > 0 {
            let mut tpos = base + insns_size * 2;
            if !insns_size.is_multiple_of(2) {
                tpos += 2; // 4-byte alignment padding before try_items
            }
            let handlers_base = tpos + (tries_size as usize) * 8;
            for i in 0..tries_size as usize {
                let toff = tpos + i * 8;
                let Some(start_addr) = r_u32(&self.raw, toff) else {
                    break;
                };
                let Some(insn_count) = r_u16(&self.raw, toff + 4) else {
                    break;
                };
                let Some(handler_off) = r_u16(&self.raw, toff + 6) else {
                    break;
                };
                let mut hpos = handlers_base + handler_off as usize;
                let mut handlers = Vec::new();
                if let Some(size) = r_sleb128(&self.raw, &mut hpos) {
                    let count = size.unsigned_abs() as usize;
                    for _ in 0..count {
                        let Some(type_idx) = r_uleb128(&self.raw, &mut hpos) else {
                            break;
                        };
                        let Some(addr) = r_uleb128(&self.raw, &mut hpos) else {
                            break;
                        };
                        let type_desc = self.types.get(type_idx as usize).cloned();
                        handlers.push(CatchHandler { type_desc, addr });
                    }
                    if size <= 0 {
                        if let Some(addr) = r_uleb128(&self.raw, &mut hpos) {
                            handlers.push(CatchHandler {
                                type_desc: None,
                                addr,
                            });
                        }
                    }
                }
                tries.push(TryBlock {
                    start_addr,
                    insn_count,
                    handlers,
                });
            }
        }

        Some(CodeItem {
            registers_size,
            ins_size,
            outs_size,
            tries_size,
            insns,
            tries,
        })
    }

    /// Disassembles a `CodeItem` into readable Dalvik instructions with resolved strings/types/fields/methods.
    pub fn disassemble(&self, code: &CodeItem) -> Vec<String> {
        let mut lines = Vec::new();
        let mut pc = 0usize;
        let insns = &code.insns;

        while pc < insns.len() {
            let word = insns[pc];
            let op = (word & 0xFF) as u8;
            let aa = (word >> 8) as u8;
            let a = (word >> 8) & 0xF;
            let b = (word >> 12) & 0xF;

            let fmt_str = |idx: usize| -> String {
                self.strings
                    .get(idx)
                    .map(|s| format!("\"{}\"", s.replace('\n', "\\n")))
                    .unwrap_or_else(|| format!("string@{idx:x}"))
            };
            let fmt_type = |idx: usize| -> String {
                self.types
                    .get(idx)
                    .cloned()
                    .unwrap_or_else(|| format!("type@{idx:x}"))
            };
            let fmt_field = |idx: usize| -> String {
                self.fields
                    .get(idx)
                    .map(|f| format!("{}->{}:{}", f.class_desc, f.name, f.field_type))
                    .unwrap_or_else(|| format!("field@{idx:x}"))
            };
            let fmt_method = |idx: usize| -> String {
                self.methods
                    .get(idx)
                    .map(|m| format!("{}->{}{}", m.class_desc, m.name, m.proto))
                    .unwrap_or_else(|| format!("method@{idx:x}"))
            };

            let (step, text) = match op {
                0x00 => {
                    // Handle pseudo-payloads (packed-switch / sparse-switch / fill-array-data)
                    if aa == 0x01 && pc + 1 < insns.len() {
                        let size = insns[pc + 1] as usize;
                        (4 + size * 2, format!("packed-switch-data ({size} entries)"))
                    } else if aa == 0x02 && pc + 1 < insns.len() {
                        let size = insns[pc + 1] as usize;
                        (2 + size * 4, format!("sparse-switch-data ({size} entries)"))
                    } else if aa == 0x03 && pc + 3 < insns.len() {
                        let elem_w = insns[pc + 1] as usize;
                        let n = (insns[pc + 2] as usize) | ((insns[pc + 3] as usize) << 16);
                        let units = (n * elem_w).div_ceil(2);
                        (4 + units, format!("fill-array-data ({n} elems)"))
                    } else {
                        (1, "nop".to_string())
                    }
                }
                0x01 => (1, format!("move v{a}, v{b}")),
                0x02 if pc + 1 < insns.len() => (2, format!("move/from16 v{aa}, v{}", insns[pc + 1])),
                0x04 => (1, format!("move-wide v{a}, v{b}")),
                0x07 => (1, format!("move-object v{a}, v{b}")),
                0x08 if pc + 1 < insns.len() => {
                    (2, format!("move-object/from16 v{aa}, v{}", insns[pc + 1]))
                }
                0x0a => (1, format!("move-result v{aa}")),
                0x0b => (1, format!("move-result-wide v{aa}")),
                0x0c => (1, format!("move-result-object v{aa}")),
                0x0d => (1, format!("move-exception v{aa}")),
                0x0e => (1, "return-void".to_string()),
                0x0f => (1, format!("return v{aa}")),
                0x10 => (1, format!("return-wide v{aa}")),
                0x11 => (1, format!("return-object v{aa}")),
                0x12 => {
                    let val = (b as i8) << 4 >> 4;
                    (1, format!("const/4 v{a}, {val}"))
                }
                0x13 if pc + 1 < insns.len() => {
                    (2, format!("const/16 v{aa}, {}", insns[pc + 1] as i16))
                }
                0x14 if pc + 2 < insns.len() => {
                    let v = (insns[pc + 1] as u32) | ((insns[pc + 2] as u32) << 16);
                    (3, format!("const v{aa}, 0x{v:x}"))
                }
                0x15 if pc + 1 < insns.len() => {
                    (2, format!("const/high16 v{aa}, 0x{:x}0000", insns[pc + 1]))
                }
                0x1a if pc + 1 < insns.len() => {
                    (2, format!("const-string v{aa}, {}", fmt_str(insns[pc + 1] as usize)))
                }
                0x1b if pc + 2 < insns.len() => {
                    let idx = (insns[pc + 1] as usize) | ((insns[pc + 2] as usize) << 16);
                    (3, format!("const-string/jumbo v{aa}, {}", fmt_str(idx)))
                }
                0x1c if pc + 1 < insns.len() => {
                    (2, format!("const-class v{aa}, {}", fmt_type(insns[pc + 1] as usize)))
                }
                0x1f if pc + 1 < insns.len() => {
                    (2, format!("check-cast v{aa}, {}", fmt_type(insns[pc + 1] as usize)))
                }
                0x20 if pc + 1 < insns.len() => {
                    (2, format!("instance-of v{a}, v{b}, {}", fmt_type(insns[pc + 1] as usize)))
                }
                0x21 => (1, format!("array-length v{a}, v{b}")),
                0x22 if pc + 1 < insns.len() => {
                    (2, format!("new-instance v{aa}, {}", fmt_type(insns[pc + 1] as usize)))
                }
                0x23 if pc + 1 < insns.len() => {
                    (2, format!("new-array v{a}, v{b}, {}", fmt_type(insns[pc + 1] as usize)))
                }
                0x27 => (1, format!("throw v{aa}")),
                0x28 => {
                    let target = pc as isize + (aa as i8) as isize;
                    (1, format!("goto :{target:04x}"))
                }
                0x29 if pc + 1 < insns.len() => {
                    let target = pc as isize + (insns[pc + 1] as i16) as isize;
                    (2, format!("goto/16 :{target:04x}"))
                }
                0x32..=0x37 if pc + 1 < insns.len() => {
                    let name = ["if-eq", "if-ne", "if-lt", "if-ge", "if-gt", "if-le"][(op - 0x32) as usize];
                    let target = pc as isize + (insns[pc + 1] as i16) as isize;
                    (2, format!("{name} v{a}, v{b}, :{target:04x}"))
                }
                0x38..=0x3d if pc + 1 < insns.len() => {
                    let name = ["if-eqz", "if-nez", "if-ltz", "if-gez", "if-gtz", "if-lez"][(op - 0x38) as usize];
                    let target = pc as isize + (insns[pc + 1] as i16) as isize;
                    (2, format!("{name} v{aa}, :{target:04x}"))
                }
                0x44..=0x51 if pc + 1 < insns.len() => {
                    let mnem = [
                        "aget",
                        "aget-wide",
                        "aget-object",
                        "aget-boolean",
                        "aget-byte",
                        "aget-char",
                        "aget-short",
                        "aput",
                        "aput-wide",
                        "aput-object",
                        "aput-boolean",
                        "aput-byte",
                        "aput-char",
                        "aput-short",
                    ][(op - 0x44) as usize];
                    let arr = insns[pc + 1] & 0xFF;
                    let idx = insns[pc + 1] >> 8;
                    (2, format!("{mnem} v{aa}, v{arr}, v{idx}"))
                }
                0x52..=0x5f if pc + 1 < insns.len() => {
                    let mnem = match op {
                        0x52 => "iget",
                        0x53 => "iget-wide",
                        0x54 => "iget-object",
                        0x55 => "iget-boolean",
                        0x56 => "iget-byte",
                        0x57 => "iget-char",
                        0x58 => "iget-short",
                        0x59 => "iput",
                        0x5a => "iput-wide",
                        0x5b => "iput-object",
                        0x5c => "iput-boolean",
                        0x5d => "iput-byte",
                        0x5e => "iput-char",
                        _ => "iput-short",
                    };
                    (2, format!("{mnem} v{a}, v{b}, {}", fmt_field(insns[pc + 1] as usize)))
                }
                0x60..=0x6d if pc + 1 < insns.len() => {
                    let mnem = match op {
                        0x60 => "sget",
                        0x61 => "sget-wide",
                        0x62 => "sget-object",
                        0x63 => "sget-boolean",
                        0x64 => "sget-byte",
                        0x65 => "sget-char",
                        0x66 => "sget-short",
                        0x67 => "sput",
                        0x68 => "sput-wide",
                        0x69 => "sput-object",
                        0x6a => "sput-boolean",
                        0x6b => "sput-byte",
                        0x6c => "sput-char",
                        _ => "sput-short",
                    };
                    (2, format!("{mnem} v{aa}, {}", fmt_field(insns[pc + 1] as usize)))
                }
                0x6e..=0x72 if pc + 2 < insns.len() => {
                    let mnem = [
                        "invoke-virtual",
                        "invoke-super",
                        "invoke-direct",
                        "invoke-static",
                        "invoke-interface",
                    ][(op - 0x6e) as usize];
                    let cnt = b as usize;
                    let midx = insns[pc + 1] as usize;
                    let args_w = insns[pc + 2];
                    let g = (aa & 0xF) as usize;
                    let raw_regs = [
                        (args_w & 0xF) as usize,
                        ((args_w >> 4) & 0xF) as usize,
                        ((args_w >> 8) & 0xF) as usize,
                        ((args_w >> 12) & 0xF) as usize,
                        g,
                    ];
                    let reg_list: Vec<String> = raw_regs[..cnt.min(5)]
                        .iter()
                        .map(|r| format!("v{r}"))
                        .collect();
                    (3, format!("{mnem} {{{}}}, {}", reg_list.join(", "), fmt_method(midx)))
                }
                0x74..=0x78 if pc + 2 < insns.len() => {
                    let mnem = [
                        "invoke-virtual/range",
                        "invoke-super/range",
                        "invoke-direct/range",
                        "invoke-static/range",
                        "invoke-interface/range",
                    ][(op - 0x74) as usize];
                    let cnt = aa as usize;
                    let midx = insns[pc + 1] as usize;
                    let start = insns[pc + 2] as usize;
                    let end = start + cnt.saturating_sub(1);
                    (3, format!("{mnem} {{v{start}..v{end}}}, {}", fmt_method(midx)))
                }
                0x90..=0xaf if pc + 1 < insns.len() => {
                    let lo = insns[pc + 1] & 0xFF;
                    let hi = insns[pc + 1] >> 8;
                    (2, format!("binop-0x{op:02x} v{aa}, v{lo}, v{hi}"))
                }
                0xb0..=0xcf => (1, format!("binop/2addr-0x{op:02x} v{a}, v{b}")),
                0xd0..=0xd7 if pc + 1 < insns.len() => {
                    (2, format!("binop/lit16-0x{op:02x} v{a}, v{b}, {}", insns[pc + 1] as i16))
                }
                0xd8..=0xe2 if pc + 1 < insns.len() => {
                    let vsrc = insns[pc + 1] & 0xFF;
                    let lit = (insns[pc + 1] >> 8) as i8;
                    (2, format!("binop/lit8-0x{op:02x} v{aa}, v{vsrc}, {lit}"))
                }
                _ => (1, format!("op_0x{op:02x} (0x{word:04x})")),
            };

            lines.push(format!("  {pc:04x}: {text}"));
            pc += step.max(1);
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_magic() {
        assert!(matches!(DexFile::parse(vec![0u8; 112]), Err(DexError::BadMagic)));
    }

    #[test]
    fn disassembles_minimal_synthetic_dex() {
        // Build minimal DEX 035 with 2 strings, 1 type, 1 proto, 1 method, 1 class, 1 code_item (const/4 + return-void)
        let mut buf = vec![0u8; 112];
        buf[0..8].copy_from_slice(b"dex\n035\0");
        buf[40..44].copy_from_slice(&0x1234_5678u32.to_le_bytes());

        // strings: "V", "LFoo;", "onCreate"
        let s_off = buf.len() as u32;
        buf.extend_from_slice(&[0u8; 12]); // 3 string_id offsets
        let s0 = buf.len() as u32;
        buf.extend_from_slice(&[1, b'V', 0]);
        let s1 = buf.len() as u32;
        buf.extend_from_slice(&[5, b'L', b'F', b'o', b'o', b';', 0]);
        let s2 = buf.len() as u32;
        buf.extend_from_slice(&[8, b'o', b'n', b'C', b'r', b'e', b'a', b't', b'e', 0]);
        while buf.len() % 4 != 0 {
            buf.push(0);
        }
        buf[s_off as usize..s_off as usize + 4].copy_from_slice(&s0.to_le_bytes());
        buf[s_off as usize + 4..s_off as usize + 8].copy_from_slice(&s1.to_le_bytes());
        buf[s_off as usize + 8..s_off as usize + 12].copy_from_slice(&s2.to_le_bytes());

        // types: 0="V", 1="LFoo;"
        let t_off = buf.len() as u32;
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());

        // protos: 0=()V
        let p_off = buf.len() as u32;
        buf.extend_from_slice(&0u32.to_le_bytes()); // shorty
        buf.extend_from_slice(&0u32.to_le_bytes()); // return type V
        buf.extend_from_slice(&0u32.to_le_bytes()); // no params

        // methods: 0=LFoo;->onCreate()V
        let m_off = buf.len() as u32;
        buf.extend_from_slice(&1u16.to_le_bytes()); // class_idx
        buf.extend_from_slice(&0u16.to_le_bytes()); // proto_idx
        buf.extend_from_slice(&2u32.to_le_bytes()); // name_idx

        // code_item: 2 regs, 1 in, 0 out, 0 tries, 2 insns (const/4 v0, 1; return-void)
        let code_off = buf.len() as u32;
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // debug_info_off
        buf.extend_from_slice(&2u32.to_le_bytes()); // insns_size
        buf.extend_from_slice(&0x1012u16.to_le_bytes()); // const/4 v0, 1
        buf.extend_from_slice(&0x000eu16.to_le_bytes()); // return-void

        // class_data_item: 0 static, 0 inst, 0 direct, 1 virtual (method 0, public=1, code_off)
        let cd_off = buf.len() as u32;
        buf.extend_from_slice(&[0, 0, 0, 1, 0, 1]);
        // encode code_off as uleb128
        let mut x = code_off;
        loop {
            let mut byte = (x & 0x7F) as u8;
            x >>= 7;
            if x != 0 {
                byte |= 0x80;
            }
            buf.push(byte);
            if x == 0 {
                break;
            }
        }
        while buf.len() % 4 != 0 {
            buf.push(0);
        }

        // class_defs: LFoo;
        let c_off = buf.len() as u32;
        buf.extend_from_slice(&1u32.to_le_bytes()); // class_idx
        buf.extend_from_slice(&1u32.to_le_bytes()); // access
        buf.extend_from_slice(&u32::MAX.to_le_bytes()); // super
        buf.extend_from_slice(&0u32.to_le_bytes()); // interfaces
        buf.extend_from_slice(&u32::MAX.to_le_bytes()); // source
        buf.extend_from_slice(&0u32.to_le_bytes()); // annotations
        buf.extend_from_slice(&cd_off.to_le_bytes()); // class_data_off
        buf.extend_from_slice(&0u32.to_le_bytes()); // static_values

        let fsz = buf.len() as u32;
        buf[32..36].copy_from_slice(&fsz.to_le_bytes());
        buf[56..60].copy_from_slice(&3u32.to_le_bytes());
        buf[60..64].copy_from_slice(&s_off.to_le_bytes());
        buf[64..68].copy_from_slice(&2u32.to_le_bytes());
        buf[68..72].copy_from_slice(&t_off.to_le_bytes());
        buf[72..76].copy_from_slice(&1u32.to_le_bytes());
        buf[76..80].copy_from_slice(&p_off.to_le_bytes());
        buf[88..92].copy_from_slice(&1u32.to_le_bytes());
        buf[92..96].copy_from_slice(&m_off.to_le_bytes());
        buf[96..100].copy_from_slice(&1u32.to_le_bytes());
        buf[100..104].copy_from_slice(&c_off.to_le_bytes());

        let dex = DexFile::parse(buf).unwrap();
        assert_eq!(dex.header.version, "035");
        assert_eq!(dex.classes.len(), 1);
        assert_eq!(dex.classes[0].descriptor, "LFoo;");
        let methods = dex.class_methods(&dex.classes[0]);
        assert_eq!(methods.len(), 1);
        let code = dex.method_code(&methods[0].1).unwrap();
        let dis = dex.disassemble(&code);
        assert_eq!(dis[0], "  0000: const/4 v0, 1");
        assert_eq!(dis[1], "  0001: return-void");
    }
}
