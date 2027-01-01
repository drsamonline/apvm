//! Memory-capped pure-Rust Dalvik register VM (`apvm-vm`).
//!
//! Designed for APVM Tier 1: zero external runtimes, configurable heap cap,
//! call-depth guard, multi-dex class resolution, and a pluggable `HostBridge`
//! for Java stdlib and Android framework shims (`apvm-fw`).

use apvm_dex::{ClassDef, CodeItem, DexFile};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;

pub type ObjId = usize;

#[derive(Debug, Clone)]
pub enum VmError {
    OutOfMemory { used: usize, limit: usize },
    StackOverflow { max_depth: usize },
    MethodNotFound(String),
    NullPointer(String),
    IndexOutOfBounds { idx: i32, len: usize },
    DivisionByZero,
    Thrown { class_desc: String, message: String },
    UnsupportedOpcode(u8, usize),
    InvalidRegister(usize),
    InvalidType(String),
    HostError(String),
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VmError::OutOfMemory { used, limit } => {
                write!(f, "Dalvik heap OOM (used {used} B > limit {limit} B)")
            }
            VmError::StackOverflow { max_depth } => {
                write!(f, "call stack overflow (limit {max_depth})")
            }
            VmError::MethodNotFound(m) => write!(f, "method not found: {m}"),
            VmError::NullPointer(ctx) => write!(f, "NullPointerException: {ctx}"),
            VmError::IndexOutOfBounds { idx, len } => {
                write!(f, "IndexOutOfBoundsException: idx={idx}, len={len}")
            }
            VmError::DivisionByZero => write!(f, "ArithmeticException: division by zero"),
            VmError::Thrown { class_desc, message } => {
                write!(f, "unhandled exception {class_desc}: {message}")
            }
            VmError::UnsupportedOpcode(op, pc) => {
                write!(f, "unsupported Dalvik opcode 0x{op:02x} at pc=0x{pc:04x}")
            }
            VmError::InvalidRegister(r) => write!(f, "invalid register v{r}"),
            VmError::InvalidType(t) => write!(f, "invalid type: {t}"),
            VmError::HostError(e) => write!(f, "host shim error: {e}"),
        }
    }
}

impl std::error::Error for VmError {}

#[derive(Debug, Clone)]
pub enum Value {
    Void,
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Null,
    Obj(ObjId),
}

impl Value {
    pub fn as_int(&self) -> i32 {
        match self {
            Value::Int(v) => *v,
            Value::Long(v) => *v as i32,
            Value::Float(v) => *v as i32,
            Value::Double(v) => *v as i32,
            _ => 0,
        }
    }

    pub fn as_long(&self) -> i64 {
        match self {
            Value::Long(v) => *v,
            Value::Int(v) => *v as i64,
            Value::Float(v) => *v as i64,
            Value::Double(v) => *v as i64,
            _ => 0,
        }
    }

    pub fn as_float(&self) -> f32 {
        match self {
            Value::Float(v) => *v,
            Value::Int(v) => *v as f32,
            Value::Long(v) => *v as f32,
            Value::Double(v) => *v as f32,
            _ => 0.0,
        }
    }

    pub fn as_double(&self) -> f64 {
        match self {
            Value::Double(v) => *v,
            Value::Float(v) => *v as f64,
            Value::Int(v) => *v as f64,
            Value::Long(v) => *v as f64,
            _ => 0.0,
        }
    }

    pub fn as_obj(&self) -> Option<ObjId> {
        match self {
            Value::Obj(id) => Some(*id),
            _ => None,
        }
    }

    pub fn is_zero_or_null(&self) -> bool {
        match self {
            Value::Void | Value::Null => true,
            Value::Int(v) => *v == 0,
            Value::Long(v) => *v == 0,
            Value::Float(v) => *v == 0.0,
            Value::Double(v) => *v == 0.0,
            Value::Obj(_) => false,
        }
    }

    pub fn same_bits(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) | (Value::Void, Value::Void) => true,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Long(a), Value::Long(b)) => a == b,
            (Value::Obj(a), Value::Obj(b)) => a == b,
            (Value::Int(0), Value::Null) | (Value::Null, Value::Int(0)) => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ObjKind {
    Plain,
    String(String),
    StringBuilder(String),
    Array(Vec<Value>),
    List(Vec<Value>),
    Map(HashMap<String, Value>),
    Bundle(HashMap<String, Value>),
    Intent {
        action: Option<String>,
        component: Option<String>,
        extras: HashMap<String, Value>,
    },
    File(PathBuf),
    SharedPrefs {
        name: String,
    },
    SharedPrefsEditor {
        prefs_name: String,
        pending: Vec<(String, Option<Value>)>,
        clear: bool,
    },
    SqliteDb {
        handle: usize,
        path: PathBuf,
    },
    Cursor {
        columns: Vec<String>,
        rows: Vec<Vec<Option<String>>>,
        pos: isize,
    },
    Toast {
        text: String,
    },
    ClassObj(String),
}

#[derive(Debug, Clone)]
pub struct ObjectInstance {
    pub class_desc: String,
    pub fields: HashMap<String, Value>,
    pub kind: ObjKind,
    pub est_bytes: usize,
}

/// Pluggable host shim interface implemented by `apvm-fw`.
pub trait HostBridge {
    /// Returns `Some(Ok(return_value))` if the bridge handled the call, or `None` to fall back to DEX bytecode.
    fn invoke(
        &mut self,
        vm: &mut DalvikVm,
        class_desc: &str,
        method_name: &str,
        proto: &str,
        is_static: bool,
        args: &[Value],
    ) -> Option<Result<Value, VmError>>;
}

/// Lightweight no-op host bridge (for standalone `apvm-vm` tests).
pub struct NoopBridge;

impl HostBridge for NoopBridge {
    fn invoke(
        &mut self,
        _vm: &mut DalvikVm,
        _class_desc: &str,
        _method_name: &str,
        _proto: &str,
        _is_static: bool,
        _args: &[Value],
    ) -> Option<Result<Value, VmError>> {
        None
    }
}

pub struct DalvikVm {
    dexes: Vec<DexFile>,
    /// Map class descriptor (e.g. `Lcom/example/MainActivity;`) -> `(dex_idx, class_def_idx)`
    class_index: HashMap<String, (usize, usize)>,
    heap: Vec<ObjectInstance>,
    heap_used_bytes: usize,
    heap_limit_bytes: usize,
    statics: HashMap<(String, String), Value>,
    clinit_done: HashSet<String>,
    max_call_depth: usize,
    call_depth: usize,
    interned_strings: HashMap<String, ObjId>,
}

impl DalvikVm {
    pub fn new(dexes: Vec<DexFile>, heap_limit_mb: usize) -> Self {
        let mut class_index = HashMap::new();
        for (di, dex) in dexes.iter().enumerate() {
            for (ci, cls) in dex.classes.iter().enumerate() {
                class_index.entry(cls.descriptor.clone()).or_insert((di, ci));
            }
        }
        Self {
            dexes,
            class_index,
            heap: Vec::new(),
            heap_used_bytes: 0,
            heap_limit_bytes: heap_limit_mb.max(1) * 1024 * 1024,
            statics: HashMap::new(),
            clinit_done: HashSet::new(),
            max_call_depth: 128,
            call_depth: 0,
            interned_strings: HashMap::new(),
        }
    }

    /// Runs `<clinit>()V` once per class on first static access or instantiation.
    fn ensure_clinit(&mut self, class_desc: &str, bridge: &mut dyn HostBridge) {
        if self.clinit_done.contains(class_desc) || !self.class_index.contains_key(class_desc) {
            return;
        }
        self.clinit_done.insert(class_desc.to_string());
        if let Some((di, code)) = self.resolve_method(class_desc, "<clinit>", "()V", false) {
            if self.call_depth < self.max_call_depth {
                self.call_depth += 1;
                let _ = self.exec_code(di, &code, &[], bridge);
                self.call_depth -= 1;
            }
        }
    }

    fn find_catch_addr(&self, code: &CodeItem, pc: usize, exc_class: &str) -> Option<usize> {
        for tb in &code.tries {
            let start = tb.start_addr as usize;
            let end = start + tb.insn_count as usize;
            if pc >= start && pc < end {
                for h in &tb.handlers {
                    match &h.type_desc {
                        None => return Some(h.addr as usize),
                        Some(td) if self.is_instance_of(exc_class, td) => return Some(h.addr as usize),
                        _ => {}
                    }
                }
            }
        }
        None
    }

    pub fn heap_used_bytes(&self) -> usize {
        self.heap_used_bytes
    }

    pub fn heap_limit_bytes(&self) -> usize {
        self.heap_limit_bytes
    }

    pub fn object_count(&self) -> usize {
        self.heap.len()
    }

    pub fn has_class(&self, class_desc: &str) -> bool {
        self.class_index.contains_key(class_desc)
    }

    pub fn get_obj(&self, id: ObjId) -> Option<&ObjectInstance> {
        self.heap.get(id)
    }

    pub fn get_obj_mut(&mut self, id: ObjId) -> Option<&mut ObjectInstance> {
        self.heap.get_mut(id)
    }

    pub fn get_string(&self, val: &Value) -> Option<String> {
        let id = val.as_obj()?;
        match &self.heap.get(id)?.kind {
            ObjKind::String(s) | ObjKind::StringBuilder(s) => Some(s.clone()),
            _ => None,
        }
    }

    pub fn set_static(&mut self, class_desc: &str, name: &str, val: Value) {
        self.statics
            .insert((class_desc.to_string(), name.to_string()), val);
    }

    pub fn get_static(&self, class_desc: &str, name: &str) -> Value {
        self.statics
            .get(&(class_desc.to_string(), name.to_string()))
            .cloned()
            .unwrap_or(Value::Int(0))
    }

    pub fn alloc_obj(&mut self, class_desc: &str, kind: ObjKind) -> Result<ObjId, VmError> {
        let est = match &kind {
            ObjKind::String(s) | ObjKind::StringBuilder(s) => 48 + s.len(),
            ObjKind::Array(v) | ObjKind::List(v) => 48 + v.len() * 16,
            _ => 64,
        };
        let next = self.heap_used_bytes.saturating_add(est);
        if next > self.heap_limit_bytes {
            return Err(VmError::OutOfMemory {
                used: next,
                limit: self.heap_limit_bytes,
            });
        }
        self.heap_used_bytes = next;
        let id = self.heap.len();
        self.heap.push(ObjectInstance {
            class_desc: class_desc.to_string(),
            fields: HashMap::new(),
            kind,
            est_bytes: est,
        });
        Ok(id)
    }

    pub fn intern_string(&mut self, s: &str) -> Result<ObjId, VmError> {
        if let Some(&id) = self.interned_strings.get(s) {
            return Ok(id);
        }
        let id = self.alloc_obj("Ljava/lang/String;", ObjKind::String(s.to_string()))?;
        self.interned_strings.insert(s.to_string(), id);
        Ok(id)
    }

    pub fn new_string(&mut self, s: String) -> Result<Value, VmError> {
        Ok(Value::Obj(self.alloc_obj("Ljava/lang/String;", ObjKind::String(s))?))
    }

    /// Finds `(dex_idx, CodeItem)` for `(class_desc, name, proto)` walking superclasses in DEX.
    fn resolve_method(
        &self,
        start_class: &str,
        name: &str,
        proto: &str,
        _is_virtual: bool,
    ) -> Option<(usize, CodeItem)> {
        let mut current = start_class.to_string();
        for _ in 0..32 {
            let &(di, ci) = self.class_index.get(&current)?;
            let dex = &self.dexes[di];
            let cls: &ClassDef = &dex.classes[ci];
            for (_virt, m) in dex.class_methods(cls) {
                if let Some(mref) = dex.methods.get(m.method_idx as usize) {
                    if mref.name == name && mref.proto == proto {
                        if let Some(code) = dex.method_code(&m) {
                            return Some((di, code));
                        }
                        return None;
                    }
                }
            }
            current = cls.superclass.as_ref()?.clone();
        }
        None
    }

    /// Returns true if `obj_class` matches or inherits from `target_class`.
    pub fn is_instance_of(&self, obj_class: &str, target_class: &str) -> bool {
        if obj_class == target_class || target_class == "Ljava/lang/Object;" {
            return true;
        }
        let mut current = obj_class.to_string();
        for _ in 0..32 {
            let Some(&(di, ci)) = self.class_index.get(&current) else {
                return false;
            };
            let Some(sup) = &self.dexes[di].classes[ci].superclass else {
                return false;
            };
            if sup == target_class {
                return true;
            }
            current = sup.clone();
        }
        false
    }

    /// Invokes a method by descriptor (`Lcom/foo/Bar;`, `onCreate`, `(Landroid/os/Bundle;)V`).
    #[allow(clippy::too_many_arguments)]
    pub fn invoke(
        &mut self,
        bridge: &mut dyn HostBridge,
        class_desc: &str,
        method_name: &str,
        proto: &str,
        is_static: bool,
        is_virtual: bool,
        args: Vec<Value>,
    ) -> Result<Value, VmError> {
        if self.call_depth >= self.max_call_depth {
            return Err(VmError::StackOverflow {
                max_depth: self.max_call_depth,
            });
        }

        // For virtual calls, dispatch on the dynamic runtime class of `this`.
        let dispatch_class = if is_virtual && !is_static {
            if let Some(id) = args.first().and_then(|v| v.as_obj()) {
                self.heap
                    .get(id)
                    .map(|o| o.class_desc.clone())
                    .unwrap_or_else(|| class_desc.to_string())
            } else {
                class_desc.to_string()
            }
        } else {
            class_desc.to_string()
        };

        // 1. Check host bridge first for java.*/android.*/androidx.* shims
        if let Some(res) = bridge.invoke(self, &dispatch_class, method_name, proto, is_static, &args)
        {
            return res;
        }
        if dispatch_class != class_desc {
            if let Some(res) = bridge.invoke(self, class_desc, method_name, proto, is_static, &args)
            {
                return res;
            }
        }

        // 2. Try resolving inside loaded DEX files
        if let Some((di, code)) = self
            .resolve_method(&dispatch_class, method_name, proto, is_virtual)
            .or_else(|| self.resolve_method(class_desc, method_name, proto, is_virtual))
        {
            self.call_depth += 1;
            let res = self.exec_code(di, &code, &args, bridge);
            self.call_depth -= 1;
            return res;
        }

        // 3. Soft-stub harmless constructors / Object.<init> so simple Android subclasses run
        if method_name == "<init>" {
            return Ok(Value::Void);
        }

        Err(VmError::MethodNotFound(format!(
            "{dispatch_class}->{method_name}{proto}"
        )))
    }

    fn exec_code(
        &mut self,
        dex_idx: usize,
        code: &CodeItem,
        args: &[Value],
        bridge: &mut dyn HostBridge,
    ) -> Result<Value, VmError> {
        let mut regs: Vec<Value> = vec![Value::Int(0); code.registers_size as usize];
        let ins_start = code.registers_size.saturating_sub(code.ins_size) as usize;
        for (i, arg) in args.iter().enumerate() {
            if ins_start + i < regs.len() {
                regs[ins_start + i] = arg.clone();
            }
        }

        let insns = &code.insns;
        let mut pc: usize = 0;
        let mut last_result = Value::Void;
        let mut steps: u64 = 0;
        const MAX_STEPS: u64 = 5_000_000;

        while pc < insns.len() {
            steps += 1;
            if steps > MAX_STEPS {
                return Err(VmError::HostError("execution step limit exceeded".to_string()));
            }

            let word = insns[pc];
            let op = (word & 0xFF) as u8;
            let aa = (word >> 8) as u8;
            let a = ((word >> 8) & 0xF) as usize;
            let b = ((word >> 12) & 0xF) as usize;

            macro_rules! get_reg {
                ($r:expr) => {
                    regs.get($r)
                        .cloned()
                        .ok_or(VmError::InvalidRegister($r))?
                };
            }
            macro_rules! set_reg {
                ($r:expr, $v:expr) => {{
                    let val = $v;
                    let slot = regs.get_mut($r).ok_or(VmError::InvalidRegister($r))?;
                    *slot = val;
                }};
            }

            match op {
                0x00 => {
                    if aa == 0x01 && pc + 1 < insns.len() {
                        let size = insns[pc + 1] as usize;
                        pc += 4 + size * 2;
                    } else if aa == 0x02 && pc + 1 < insns.len() {
                        let size = insns[pc + 1] as usize;
                        pc += 2 + size * 4;
                    } else if aa == 0x03 && pc + 3 < insns.len() {
                        let ew = insns[pc + 1] as usize;
                        let n = (insns[pc + 2] as usize) | ((insns[pc + 3] as usize) << 16);
                        pc += 4 + (n * ew).div_ceil(2);
                    } else {
                        pc += 1;
                    }
                }
                // move / move-object / move-wide
                0x01 | 0x07 => {
                    let v = get_reg!(b);
                    set_reg!(a, v);
                    pc += 1;
                }
                0x02 | 0x08 => {
                    let src = insns[pc + 1] as usize;
                    let v = get_reg!(src);
                    set_reg!(aa as usize, v);
                    pc += 2;
                }
                0x03 | 0x09 => {
                    let dst = insns[pc + 1] as usize;
                    let src = insns[pc + 2] as usize;
                    let v = get_reg!(src);
                    set_reg!(dst, v);
                    pc += 3;
                }
                0x04 => {
                    let v = get_reg!(b);
                    set_reg!(a, v);
                    pc += 1;
                }
                0x05 => {
                    let src = insns[pc + 1] as usize;
                    let v = get_reg!(src);
                    set_reg!(aa as usize, v);
                    pc += 2;
                }
                0x0a..=0x0c => {
                    set_reg!(aa as usize, last_result.clone());
                    pc += 1;
                }
                0x0d => {
                    set_reg!(aa as usize, last_result.clone());
                    pc += 1;
                }
                // return*
                0x0e => return Ok(Value::Void),
                0x0f..=0x11 => return Ok(get_reg!(aa as usize)),

                // const*
                0x12 => {
                    let val = ((b as i8) << 4 >> 4) as i32;
                    set_reg!(a, Value::Int(val));
                    pc += 1;
                }
                0x13 => {
                    set_reg!(aa as usize, Value::Int(insns[pc + 1] as i16 as i32));
                    pc += 2;
                }
                0x14 => {
                    let v = (insns[pc + 1] as u32) | ((insns[pc + 2] as u32) << 16);
                    set_reg!(aa as usize, Value::Int(v as i32));
                    pc += 3;
                }
                0x15 => {
                    let v = (insns[pc + 1] as u32) << 16;
                    set_reg!(aa as usize, Value::Int(v as i32));
                    pc += 2;
                }
                0x16 => {
                    set_reg!(aa as usize, Value::Long(insns[pc + 1] as i16 as i64));
                    pc += 2;
                }
                0x17 => {
                    let v = (insns[pc + 1] as u32) | ((insns[pc + 2] as u32) << 16);
                    set_reg!(aa as usize, Value::Long(v as i32 as i64));
                    pc += 3;
                }
                0x18 => {
                    let lo = (insns[pc + 1] as u64) | ((insns[pc + 2] as u64) << 16);
                    let hi = (insns[pc + 3] as u64) | ((insns[pc + 4] as u64) << 16);
                    set_reg!(aa as usize, Value::Long((lo | (hi << 32)) as i64));
                    pc += 5;
                }
                0x19 => {
                    let v = (insns[pc + 1] as u64) << 48;
                    set_reg!(aa as usize, Value::Long(v as i64));
                    pc += 2;
                }
                0x1a => {
                    let sidx = insns[pc + 1] as usize;
                    let s = self.dexes[dex_idx]
                        .strings
                        .get(sidx)
                        .cloned()
                        .unwrap_or_default();
                    let oid = self.intern_string(&s)?;
                    set_reg!(aa as usize, Value::Obj(oid));
                    pc += 2;
                }
                0x1b => {
                    let sidx = (insns[pc + 1] as usize) | ((insns[pc + 2] as usize) << 16);
                    let s = self.dexes[dex_idx]
                        .strings
                        .get(sidx)
                        .cloned()
                        .unwrap_or_default();
                    let oid = self.intern_string(&s)?;
                    set_reg!(aa as usize, Value::Obj(oid));
                    pc += 3;
                }
                0x1c => {
                    let tidx = insns[pc + 1] as usize;
                    let t = self.dexes[dex_idx]
                        .types
                        .get(tidx)
                        .cloned()
                        .unwrap_or_default();
                    let oid = self.alloc_obj("Ljava/lang/Class;", ObjKind::ClassObj(t))?;
                    set_reg!(aa as usize, Value::Obj(oid));
                    pc += 2;
                }

                // monitor-enter / monitor-exit (single-threaded VM: no-op)
                0x1d | 0x1e => pc += 1,

                // check-cast / instance-of
                0x1f => {
                    let tidx = insns[pc + 1] as usize;
                    let tdesc = self.dexes[dex_idx]
                        .types
                        .get(tidx)
                        .cloned()
                        .unwrap_or_default();
                    if let Some(oid) = get_reg!(aa as usize).as_obj() {
                        let ocls = self.heap[oid].class_desc.clone();
                        if !self.is_instance_of(&ocls, &tdesc) && !tdesc.starts_with('[') {
                            return Err(VmError::InvalidType(format!("cannot cast {ocls} to {tdesc}")));
                        }
                    }
                    pc += 2;
                }
                0x20 => {
                    let tidx = insns[pc + 1] as usize;
                    let tdesc = self.dexes[dex_idx]
                        .types
                        .get(tidx)
                        .cloned()
                        .unwrap_or_default();
                    let res = match get_reg!(b).as_obj() {
                        Some(oid) => {
                            let ocls = self.heap[oid].class_desc.clone();
                            self.is_instance_of(&ocls, &tdesc)
                        }
                        None => false,
                    };
                    set_reg!(a, Value::Int(res as i32));
                    pc += 2;
                }

                // array-length / new-instance / new-array
                0x21 => {
                    let oid = get_reg!(b)
                        .as_obj()
                        .ok_or_else(|| VmError::NullPointer("array-length".into()))?;
                    let len = match &self.heap[oid].kind {
                        ObjKind::Array(v) => v.len() as i32,
                        _ => return Err(VmError::InvalidType("not an array".into())),
                    };
                    set_reg!(a, Value::Int(len));
                    pc += 1;
                }
                0x22 => {
                    let tidx = insns[pc + 1] as usize;
                    let tdesc = self.dexes[dex_idx]
                        .types
                        .get(tidx)
                        .cloned()
                        .unwrap_or_default();
                    self.ensure_clinit(&tdesc, bridge);
                    let kind = match tdesc.as_str() {
                        "Ljava/lang/StringBuilder;" => ObjKind::StringBuilder(String::new()),
                        "Ljava/lang/String;" => ObjKind::String(String::new()),
                        "Ljava/util/ArrayList;" => ObjKind::List(Vec::new()),
                        "Ljava/util/HashMap;" => ObjKind::Map(HashMap::new()),
                        "Landroid/os/Bundle;" => ObjKind::Bundle(HashMap::new()),
                        "Landroid/content/Intent;" => ObjKind::Intent {
                            action: None,
                            component: None,
                            extras: HashMap::new(),
                        },
                        _ => ObjKind::Plain,
                    };
                    let oid = self.alloc_obj(&tdesc, kind)?;
                    set_reg!(aa as usize, Value::Obj(oid));
                    pc += 2;
                }
                0x23 => {
                    let tidx = insns[pc + 1] as usize;
                    let tdesc = self.dexes[dex_idx]
                        .types
                        .get(tidx)
                        .cloned()
                        .unwrap_or_default();
                    let len = get_reg!(b).as_int().max(0) as usize;
                    let default = if tdesc.contains('L') || tdesc.starts_with("[[") {
                        Value::Null
                    } else {
                        Value::Int(0)
                    };
                    let oid = self.alloc_obj(&tdesc, ObjKind::Array(vec![default; len]))?;
                    set_reg!(a, Value::Obj(oid));
                    pc += 2;
                }

                // filled-new-array
                0x24 => {
                    let cnt = b.min(5);
                    let tidx = insns[pc + 1] as usize;
                    let aw = insns[pc + 2];
                    let tdesc = self.dexes[dex_idx]
                        .types
                        .get(tidx)
                        .cloned()
                        .unwrap_or_else(|| "[Ljava/lang/Object;".to_string());
                    let raw_regs = [
                        (aw & 0xF) as usize,
                        ((aw >> 4) & 0xF) as usize,
                        ((aw >> 8) & 0xF) as usize,
                        ((aw >> 12) & 0xF) as usize,
                        (aa & 0xF) as usize,
                    ];
                    let mut elems = Vec::with_capacity(cnt);
                    for &r in &raw_regs[..cnt] {
                        elems.push(get_reg!(r));
                    }
                    let oid = self.alloc_obj(&tdesc, ObjKind::Array(elems))?;
                    last_result = Value::Obj(oid);
                    pc += 3;
                }
                // filled-new-array/range
                0x25 => {
                    let cnt = aa as usize;
                    let tidx = insns[pc + 1] as usize;
                    let start = insns[pc + 2] as usize;
                    let tdesc = self.dexes[dex_idx]
                        .types
                        .get(tidx)
                        .cloned()
                        .unwrap_or_else(|| "[Ljava/lang/Object;".to_string());
                    let mut elems = Vec::with_capacity(cnt);
                    for i in 0..cnt {
                        elems.push(get_reg!(start + i));
                    }
                    let oid = self.alloc_obj(&tdesc, ObjKind::Array(elems))?;
                    last_result = Value::Obj(oid);
                    pc += 3;
                }
                // fill-array-data
                0x26 => {
                    let arr_id = get_reg!(aa as usize)
                        .as_obj()
                        .ok_or_else(|| VmError::NullPointer("fill-array-data".into()))?;
                    let off = ((insns[pc + 1] as u32) | ((insns[pc + 2] as u32) << 16)) as i32;
                    let tpc = (pc as isize + off as isize) as usize;
                    if tpc + 3 < insns.len() && insns[tpc] == 0x0300 {
                        let ew = insns[tpc + 1] as usize;
                        let count = (insns[tpc + 2] as usize) | ((insns[tpc + 3] as usize) << 16);
                        let mut bytes = Vec::with_capacity(count * ew);
                        let data_start = tpc + 4;
                        let words = (count * ew).div_ceil(2);
                        for w in &insns[data_start..data_start.saturating_add(words).min(insns.len())] {
                            bytes.push((*w & 0xFF) as u8);
                            bytes.push((*w >> 8) as u8);
                        }
                        if let ObjKind::Array(ref mut arr) = self.heap[arr_id].kind {
                            for i in 0..count.min(arr.len()) {
                                let p = i * ew;
                                arr[i] = match ew {
                                    1 if p < bytes.len() => Value::Int(bytes[p] as i8 as i32),
                                    2 if p + 1 < bytes.len() => {
                                        Value::Int(i16::from_le_bytes([bytes[p], bytes[p + 1]]) as i32)
                                    }
                                    4 if p + 3 < bytes.len() => Value::Int(i32::from_le_bytes([
                                        bytes[p],
                                        bytes[p + 1],
                                        bytes[p + 2],
                                        bytes[p + 3],
                                    ])),
                                    8 if p + 7 < bytes.len() => Value::Long(i64::from_le_bytes([
                                        bytes[p],
                                        bytes[p + 1],
                                        bytes[p + 2],
                                        bytes[p + 3],
                                        bytes[p + 4],
                                        bytes[p + 5],
                                        bytes[p + 6],
                                        bytes[p + 7],
                                    ])),
                                    _ => Value::Int(0),
                                };
                            }
                        }
                    }
                    pc += 3;
                }

                // throw (with try/catch unwind)
                0x27 => {
                    let val = get_reg!(aa as usize);
                    let (cls, msg) = match val.as_obj() {
                        Some(id) => {
                            let obj = &self.heap[id];
                            let m = obj
                                .fields
                                .get("detailMessage")
                                .and_then(|v| self.get_string(v))
                                .unwrap_or_default();
                            (obj.class_desc.clone(), m)
                        }
                        None => ("Ljava/lang/NullPointerException;".into(), "null thrown".into()),
                    };
                    if let Some(handler_pc) = self.find_catch_addr(code, pc, &cls) {
                        last_result = val;
                        pc = handler_pc;
                    } else {
                        return Err(VmError::Thrown {
                            class_desc: cls,
                            message: msg,
                        });
                    }
                }

                // goto*
                0x28 => pc = (pc as isize + (aa as i8) as isize) as usize,
                0x29 => pc = (pc as isize + (insns[pc + 1] as i16) as isize) as usize,
                0x2a => {
                    let off = ((insns[pc + 1] as u32) | ((insns[pc + 2] as u32) << 16)) as i32;
                    pc = (pc as isize + off as isize) as usize;
                }

                // packed-switch
                0x2b => {
                    let key = get_reg!(aa as usize).as_int();
                    let off = ((insns[pc + 1] as u32) | ((insns[pc + 2] as u32) << 16)) as i32;
                    let tpc = (pc as isize + off as isize) as usize;
                    let mut jumped = false;
                    if tpc + 3 < insns.len() && insns[tpc] == 0x0100 {
                        let size = insns[tpc + 1] as i32;
                        let first_key = ((insns[tpc + 2] as u32) | ((insns[tpc + 3] as u32) << 16)) as i32;
                        let idx = key.wrapping_sub(first_key);
                        if idx >= 0 && idx < size {
                            let ep = tpc + 4 + (idx as usize) * 2;
                            if ep + 1 < insns.len() {
                                let tgt = ((insns[ep] as u32) | ((insns[ep + 1] as u32) << 16)) as i32;
                                pc = (pc as isize + tgt as isize) as usize;
                                jumped = true;
                            }
                        }
                    }
                    if !jumped {
                        pc += 3;
                    }
                }

                // sparse-switch
                0x2c => {
                    let key = get_reg!(aa as usize).as_int();
                    let off = ((insns[pc + 1] as u32) | ((insns[pc + 2] as u32) << 16)) as i32;
                    let tpc = (pc as isize + off as isize) as usize;
                    let mut jumped = false;
                    if tpc + 1 < insns.len() && insns[tpc] == 0x0200 {
                        let size = insns[tpc + 1] as usize;
                        let keys_base = tpc + 2;
                        let tgts_base = keys_base + size * 2;
                        for i in 0..size {
                            let kp = keys_base + i * 2;
                            let tp = tgts_base + i * 2;
                            if kp + 1 < insns.len() && tp + 1 < insns.len() {
                                let k = ((insns[kp] as u32) | ((insns[kp + 1] as u32) << 16)) as i32;
                                if k == key {
                                    let tgt = ((insns[tp] as u32) | ((insns[tp + 1] as u32) << 16)) as i32;
                                    pc = (pc as isize + tgt as isize) as usize;
                                    jumped = true;
                                    break;
                                }
                            }
                        }
                    }
                    if !jumped {
                        pc += 3;
                    }
                }

                // cmp*
                0x2d | 0x2e => {
                    let v1 = get_reg!(insns[pc + 1] as usize & 0xFF).as_float();
                    let v2 = get_reg!((insns[pc + 1] >> 8) as usize).as_float();
                    let r = if v1 < v2 {
                        -1
                    } else if v1 > v2 {
                        1
                    } else if v1 == v2 {
                        0
                    } else if op == 0x2e {
                        1
                    } else {
                        -1
                    };
                    set_reg!(aa as usize, Value::Int(r));
                    pc += 2;
                }
                0x2f | 0x30 => {
                    let v1 = get_reg!(insns[pc + 1] as usize & 0xFF).as_double();
                    let v2 = get_reg!((insns[pc + 1] >> 8) as usize).as_double();
                    let r = if v1 < v2 {
                        -1
                    } else if v1 > v2 {
                        1
                    } else if v1 == v2 {
                        0
                    } else if op == 0x30 {
                        1
                    } else {
                        -1
                    };
                    set_reg!(aa as usize, Value::Int(r));
                    pc += 2;
                }
                0x31 => {
                    let v1 = get_reg!(insns[pc + 1] as usize & 0xFF).as_long();
                    let v2 = get_reg!((insns[pc + 1] >> 8) as usize).as_long();
                    set_reg!(aa as usize, Value::Int(v1.cmp(&v2) as i32));
                    pc += 2;
                }

                // if-test
                0x32..=0x37 => {
                    let va = get_reg!(a);
                    let vb = get_reg!(b);
                    let cond = match op {
                        0x32 => va.same_bits(&vb),
                        0x33 => !va.same_bits(&vb),
                        0x34 => va.as_int() < vb.as_int(),
                        0x35 => va.as_int() >= vb.as_int(),
                        0x36 => va.as_int() > vb.as_int(),
                        _ => va.as_int() <= vb.as_int(),
                    };
                    if cond {
                        pc = (pc as isize + insns[pc + 1] as i16 as isize) as usize;
                    } else {
                        pc += 2;
                    }
                }
                // if-testz
                0x38..=0x3d => {
                    let va = get_reg!(aa as usize);
                    let cond = match op {
                        0x38 => va.is_zero_or_null(),
                        0x39 => !va.is_zero_or_null(),
                        0x3a => va.as_int() < 0,
                        0x3b => va.as_int() >= 0,
                        0x3c => va.as_int() > 0,
                        _ => va.as_int() <= 0,
                    };
                    if cond {
                        pc = (pc as isize + insns[pc + 1] as i16 as isize) as usize;
                    } else {
                        pc += 2;
                    }
                }

                // aget*
                0x44..=0x4a => {
                    let arr_r = (insns[pc + 1] & 0xFF) as usize;
                    let idx_r = (insns[pc + 1] >> 8) as usize;
                    let oid = get_reg!(arr_r)
                        .as_obj()
                        .ok_or_else(|| VmError::NullPointer("aget".into()))?;
                    let idx = get_reg!(idx_r).as_int();
                    let val = match &self.heap[oid].kind {
                        ObjKind::Array(v) => {
                            if idx < 0 || (idx as usize) >= v.len() {
                                return Err(VmError::IndexOutOfBounds { idx, len: v.len() });
                            }
                            v[idx as usize].clone()
                        }
                        _ => return Err(VmError::InvalidType("aget on non-array".into())),
                    };
                    set_reg!(aa as usize, val);
                    pc += 2;
                }
                // aput*
                0x4b..=0x51 => {
                    let arr_r = (insns[pc + 1] & 0xFF) as usize;
                    let idx_r = (insns[pc + 1] >> 8) as usize;
                    let oid = get_reg!(arr_r)
                        .as_obj()
                        .ok_or_else(|| VmError::NullPointer("aput".into()))?;
                    let idx = get_reg!(idx_r).as_int();
                    let val = get_reg!(aa as usize);
                    match &mut self.heap[oid].kind {
                        ObjKind::Array(v) => {
                            if idx < 0 || (idx as usize) >= v.len() {
                                return Err(VmError::IndexOutOfBounds { idx, len: v.len() });
                            }
                            v[idx as usize] = val;
                        }
                        _ => return Err(VmError::InvalidType("aput on non-array".into())),
                    }
                    pc += 2;
                }

                // iget*
                0x52..=0x58 => {
                    let fidx = insns[pc + 1] as usize;
                    let fname = self.dexes[dex_idx]
                        .fields
                        .get(fidx)
                        .map(|f| f.name.clone())
                        .unwrap_or_default();
                    let oid = get_reg!(b)
                        .as_obj()
                        .ok_or_else(|| VmError::NullPointer(format!("iget {fname}")))?;
                    let val = self.heap[oid]
                        .fields
                        .get(&fname)
                        .cloned()
                        .unwrap_or(if op == 0x54 { Value::Null } else { Value::Int(0) });
                    set_reg!(a, val);
                    pc += 2;
                }
                // iput*
                0x59..=0x5f => {
                    let fidx = insns[pc + 1] as usize;
                    let fname = self.dexes[dex_idx]
                        .fields
                        .get(fidx)
                        .map(|f| f.name.clone())
                        .unwrap_or_default();
                    let oid = get_reg!(b)
                        .as_obj()
                        .ok_or_else(|| VmError::NullPointer(format!("iput {fname}")))?;
                    let val = get_reg!(a);
                    self.heap[oid].fields.insert(fname, val);
                    pc += 2;
                }
                // sget*
                0x60..=0x66 => {
                    let fidx = insns[pc + 1] as usize;
                    let (cls, name) = self.dexes[dex_idx]
                        .fields
                        .get(fidx)
                        .map(|f| (f.class_desc.clone(), f.name.clone()))
                        .unwrap_or_default();
                    self.ensure_clinit(&cls, bridge);
                    let val = self.get_static(&cls, &name);
                    set_reg!(aa as usize, val);
                    pc += 2;
                }
                // sput*
                0x67..=0x6d => {
                    let fidx = insns[pc + 1] as usize;
                    let (cls, name) = self.dexes[dex_idx]
                        .fields
                        .get(fidx)
                        .map(|f| (f.class_desc.clone(), f.name.clone()))
                        .unwrap_or_default();
                    self.ensure_clinit(&cls, bridge);
                    let val = get_reg!(aa as usize);
                    self.set_static(&cls, &name, val);
                    pc += 2;
                }

                // invoke-*
                0x6e..=0x72 => {
                    let cnt = b.min(5);
                    let midx = insns[pc + 1] as usize;
                    let aw = insns[pc + 2];
                    let raw_regs = [
                        (aw & 0xF) as usize,
                        ((aw >> 4) & 0xF) as usize,
                        ((aw >> 8) & 0xF) as usize,
                        ((aw >> 12) & 0xF) as usize,
                        (aa & 0xF) as usize,
                    ];
                    let mut call_args = Vec::with_capacity(cnt);
                    for &r in &raw_regs[..cnt] {
                        call_args.push(get_reg!(r));
                    }
                    let (c, n, p) = {
                        let mr = &self.dexes[dex_idx].methods[midx];
                        (mr.class_desc.clone(), mr.name.clone(), mr.proto.clone())
                    };
                    let is_static = op == 0x71;
                    let is_virtual = op == 0x6e || op == 0x72;
                    last_result = self.invoke(bridge, &c, &n, &p, is_static, is_virtual, call_args)?;
                    pc += 3;
                }
                // invoke-*/range
                0x74..=0x78 => {
                    let cnt = aa as usize;
                    let midx = insns[pc + 1] as usize;
                    let start = insns[pc + 2] as usize;
                    let mut call_args = Vec::with_capacity(cnt);
                    for i in 0..cnt {
                        call_args.push(get_reg!(start + i));
                    }
                    let (c, n, p) = {
                        let mr = &self.dexes[dex_idx].methods[midx];
                        (mr.class_desc.clone(), mr.name.clone(), mr.proto.clone())
                    };
                    let is_static = op == 0x77;
                    let is_virtual = op == 0x74 || op == 0x78;
                    last_result = self.invoke(bridge, &c, &n, &p, is_static, is_virtual, call_args)?;
                    pc += 3;
                }

                // Unary ops
                0x7b => {
                    set_reg!(a, Value::Int(get_reg!(b).as_int().wrapping_neg()));
                    pc += 1;
                }
                0x7c => {
                    set_reg!(a, Value::Int(!get_reg!(b).as_int()));
                    pc += 1;
                }
                0x81 => {
                    set_reg!(a, Value::Long(get_reg!(b).as_int() as i64));
                    pc += 1;
                }
                0x82 => {
                    set_reg!(a, Value::Float(get_reg!(b).as_int() as f32));
                    pc += 1;
                }
                0x83 => {
                    set_reg!(a, Value::Double(get_reg!(b).as_int() as f64));
                    pc += 1;
                }
                0x84 => {
                    set_reg!(a, Value::Int(get_reg!(b).as_long() as i32));
                    pc += 1;
                }
                0x87 => {
                    set_reg!(a, Value::Int(get_reg!(b).as_float() as i32));
                    pc += 1;
                }
                0x8a => {
                    set_reg!(a, Value::Int(get_reg!(b).as_double() as i32));
                    pc += 1;
                }

                // Binary int ops (vAA = vBB op vCC)
                0x90..=0x9a => {
                    let x = get_reg!((insns[pc + 1] & 0xFF) as usize).as_int();
                    let y = get_reg!((insns[pc + 1] >> 8) as usize).as_int();
                    let r = exec_bin_int(op - 0x90, x, y)?;
                    set_reg!(aa as usize, Value::Int(r));
                    pc += 2;
                }
                // Binary long ops
                0x9b..=0xa5 => {
                    let x = get_reg!((insns[pc + 1] & 0xFF) as usize).as_long();
                    let y = get_reg!((insns[pc + 1] >> 8) as usize).as_long();
                    let r = exec_bin_long(op - 0x9b, x, y)?;
                    set_reg!(aa as usize, Value::Long(r));
                    pc += 2;
                }
                // Binary float ops (vAA = vBB op vCC)
                0xa6..=0xaa => {
                    let x = get_reg!((insns[pc + 1] & 0xFF) as usize).as_float();
                    let y = get_reg!((insns[pc + 1] >> 8) as usize).as_float();
                    let r = match op {
                        0xa6 => x + y,
                        0xa7 => x - y,
                        0xa8 => x * y,
                        0xa9 => x / y,
                        _ => x % y,
                    };
                    set_reg!(aa as usize, Value::Float(r));
                    pc += 2;
                }
                // Binary double ops (vAA = vBB op vCC)
                0xab..=0xaf => {
                    let x = get_reg!((insns[pc + 1] & 0xFF) as usize).as_double();
                    let y = get_reg!((insns[pc + 1] >> 8) as usize).as_double();
                    let r = match op {
                        0xab => x + y,
                        0xac => x - y,
                        0xad => x * y,
                        0xae => x / y,
                        _ => x % y,
                    };
                    set_reg!(aa as usize, Value::Double(r));
                    pc += 2;
                }
                // Binary int/2addr
                0xb0..=0xba => {
                    let x = get_reg!(a).as_int();
                    let y = get_reg!(b).as_int();
                    let r = exec_bin_int(op - 0xb0, x, y)?;
                    set_reg!(a, Value::Int(r));
                    pc += 1;
                }
                // Binary long/2addr
                0xbb..=0xc5 => {
                    let x = get_reg!(a).as_long();
                    let y = get_reg!(b).as_long();
                    let r = exec_bin_long(op - 0xbb, x, y)?;
                    set_reg!(a, Value::Long(r));
                    pc += 1;
                }
                // Binary float/2addr
                0xc6..=0xca => {
                    let x = get_reg!(a).as_float();
                    let y = get_reg!(b).as_float();
                    let r = match op {
                        0xc6 => x + y,
                        0xc7 => x - y,
                        0xc8 => x * y,
                        0xc9 => x / y,
                        _ => x % y,
                    };
                    set_reg!(a, Value::Float(r));
                    pc += 1;
                }
                // Binary double/2addr
                0xcb..=0xcf => {
                    let x = get_reg!(a).as_double();
                    let y = get_reg!(b).as_double();
                    let r = match op {
                        0xcb => x + y,
                        0xcc => x - y,
                        0xcd => x * y,
                        0xce => x / y,
                        _ => x % y,
                    };
                    set_reg!(a, Value::Double(r));
                    pc += 1;
                }
                // Binary int/lit16
                0xd0..=0xd7 => {
                    let x = get_reg!(b).as_int();
                    let lit = insns[pc + 1] as i16 as i32;
                    let r = match op {
                        0xd0 => x.wrapping_add(lit),
                        0xd1 => lit.wrapping_sub(x),
                        0xd2 => x.wrapping_mul(lit),
                        0xd3 => {
                            if lit == 0 {
                                return Err(VmError::DivisionByZero);
                            }
                            x.wrapping_div(lit)
                        }
                        0xd4 => {
                            if lit == 0 {
                                return Err(VmError::DivisionByZero);
                            }
                            x.wrapping_rem(lit)
                        }
                        0xd5 => x & lit,
                        0xd6 => x | lit,
                        _ => x ^ lit,
                    };
                    set_reg!(a, Value::Int(r));
                    pc += 2;
                }
                // Binary int/lit8
                0xd8..=0xe2 => {
                    let x = get_reg!((insns[pc + 1] & 0xFF) as usize).as_int();
                    let lit = ((insns[pc + 1] >> 8) as i8) as i32;
                    let r = exec_bin_int(op - 0xd8, x, lit)?;
                    set_reg!(aa as usize, Value::Int(r));
                    pc += 2;
                }
                _ => return Err(VmError::UnsupportedOpcode(op, pc)),
            }
        }

        Ok(Value::Void)
    }
}

fn exec_bin_int(kind: u8, x: i32, y: i32) -> Result<i32, VmError> {
    Ok(match kind {
        0 => x.wrapping_add(y),
        1 => x.wrapping_sub(y),
        2 => x.wrapping_mul(y),
        3 => {
            if y == 0 {
                return Err(VmError::DivisionByZero);
            }
            x.wrapping_div(y)
        }
        4 => {
            if y == 0 {
                return Err(VmError::DivisionByZero);
            }
            x.wrapping_rem(y)
        }
        5 => x & y,
        6 => x | y,
        7 => x ^ y,
        8 => x.wrapping_shl(y as u32),
        9 => x.wrapping_shr(y as u32),
        _ => (x as u32).wrapping_shr(y as u32) as i32,
    })
}

fn exec_bin_long(kind: u8, x: i64, y: i64) -> Result<i64, VmError> {
    Ok(match kind {
        0 => x.wrapping_add(y),
        1 => x.wrapping_sub(y),
        2 => x.wrapping_mul(y),
        3 => {
            if y == 0 {
                return Err(VmError::DivisionByZero);
            }
            x.wrapping_div(y)
        }
        4 => {
            if y == 0 {
                return Err(VmError::DivisionByZero);
            }
            x.wrapping_rem(y)
        }
        5 => x & y,
        6 => x | y,
        7 => x ^ y,
        8 => x.wrapping_shl(y as u32),
        9 => x.wrapping_shr(y as u32),
        _ => (x as u64).wrapping_shr(y as u32) as i64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_heap_oom_limit() {
        let mut vm = DalvikVm::new(vec![], 1); // 1 MB limit
        let big = vec![Value::Int(0); 100_000]; // ~1.6 MB est
        let err = vm.alloc_obj("[I", ObjKind::Array(big)).unwrap_err();
        assert!(matches!(err, VmError::OutOfMemory { .. }));
    }
}
