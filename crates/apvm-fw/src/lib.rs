//! Minimal Java stdlib and Android SDK shims (`apvm-fw`).
//!
//! Provides sandboxed `File`, persistent JSON `SharedPreferences`, real `winsqlite3.dll`
//! `SQLiteDatabase`/`Cursor`, `Bundle`, `Intent`, `Log`, `Toast`, and `Activity` lifecycle state.

pub mod sqlite;

use apvm_apk::ResourceTable;
use apvm_vm::{DalvikVm, HostBridge, ObjKind, Value, VmError};
use serde_json::{Map as JsonMap, Value as JsonValue};
use sqlite::{SqliteApi, SqliteDb};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub level: char,
    pub tag: String,
    pub message: String,
}

pub struct AndroidFramework {
    pub package_name: String,
    pub sandbox_dir: PathBuf,
    pub resources: Option<ResourceTable>,
    pub logs: Vec<LogEntry>,
    pub toasts: Vec<String>,
    pub content_view_res_id: Option<u32>,
    pub started_activities: Vec<String>,
    pub finished: bool,
    pub allow_internet: bool,
    sqlite_api: Option<SqliteApi>,
    sqlite_dbs: Vec<Option<SqliteDb>>,
    start_instant: std::time::Instant,
}

impl AndroidFramework {
    pub fn new(package_name: String, sandbox_dir: PathBuf, resources: Option<ResourceTable>) -> Self {
        let _ = fs::create_dir_all(sandbox_dir.join("files"));
        let _ = fs::create_dir_all(sandbox_dir.join("cache"));
        let _ = fs::create_dir_all(sandbox_dir.join("shared_prefs"));
        let _ = fs::create_dir_all(sandbox_dir.join("databases"));

        Self {
            package_name,
            sandbox_dir,
            resources,
            logs: Vec::new(),
            toasts: Vec::new(),
            content_view_res_id: None,
            started_activities: Vec::new(),
            finished: false,
            allow_internet: true,
            sqlite_api: SqliteApi::load().ok(),
            sqlite_dbs: Vec::new(),
            start_instant: std::time::Instant::now(),
        }
    }

    /// Resolves a relative path safely inside `sandbox_dir` (rejects path traversal).
    pub fn safe_sandbox_path(&self, raw: &str) -> PathBuf {
        let cleaned = raw.replace('\\', "/");
        let stripped = cleaned
            .trim_start_matches('/')
            .split('/')
            .filter(|seg| !seg.is_empty() && *seg != "." && *seg != "..")
            .collect::<Vec<_>>()
            .join("/");
        self.sandbox_dir.join(stripped)
    }

    fn prefs_file(&self, name: &str) -> PathBuf {
        let safe_name: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            .collect();
        self.sandbox_dir
            .join("shared_prefs")
            .join(format!("{safe_name}.json"))
    }

    fn load_prefs(&self, name: &str) -> JsonMap<String, JsonValue> {
        let path = self.prefs_file(name);
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<JsonMap<String, JsonValue>>(&s).ok())
            .unwrap_or_default()
    }

    fn save_prefs(&self, name: &str, map: &JsonMap<String, JsonValue>) -> Result<(), VmError> {
        let path = self.prefs_file(name);
        if let Some(p) = path.parent() {
            let _ = fs::create_dir_all(p);
        }
        let text = serde_json::to_string_pretty(map).map_err(|e| VmError::HostError(e.to_string()))?;
        fs::write(path, text).map_err(|e| VmError::HostError(e.to_string()))
    }

    fn ensure_sqlite(&mut self) -> Result<&SqliteApi, VmError> {
        if self.sqlite_api.is_none() {
            self.sqlite_api = Some(SqliteApi::load().map_err(VmError::HostError)?);
        }
        Ok(self.sqlite_api.as_ref().unwrap())
    }

    fn push_log(&mut self, level: char, tag: String, message: String) {
        self.logs.push(LogEntry {
            level,
            tag,
            message,
        });
    }

    fn value_to_display(vm: &DalvikVm, v: &Value) -> String {
        match v {
            Value::Void => String::new(),
            Value::Null => "null".to_string(),
            Value::Int(i) => i.to_string(),
            Value::Long(l) => l.to_string(),
            Value::Float(f) => f.to_string(),
            Value::Double(d) => d.to_string(),
            Value::Obj(_) => vm.get_string(v).unwrap_or_else(|| "[Object]".to_string()),
        }
    }

    fn db_path(&self, name: &str) -> PathBuf {
        let p = Path::new(name);
        let fname = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "app.db".to_string());
        self.sandbox_dir.join("databases").join(fname)
    }
}

impl Drop for AndroidFramework {
    fn drop(&mut self) {
        if let Some(ref api) = self.sqlite_api {
            for slot in &mut self.sqlite_dbs {
                if let Some(db) = slot.take() {
                    db.close(api);
                }
            }
        }
    }
}

impl HostBridge for AndroidFramework {
    fn invoke(
        &mut self,
        vm: &mut DalvikVm,
        class_desc: &str,
        method_name: &str,
        proto: &str,
        _is_static: bool,
        args: &[Value],
    ) -> Option<Result<Value, VmError>> {
        match (class_desc, method_name) {
            // --- java.lang.Object ---
            ("Ljava/lang/Object;", "<init>") => Some(Ok(Value::Void)),
            ("Ljava/lang/Object;", "hashCode") => {
                Some(Ok(Value::Int(args.first().and_then(|v| v.as_obj()).unwrap_or(0) as i32)))
            }
            ("Ljava/lang/Object;", "equals") => {
                let eq = args
                    .first()
                    .zip(args.get(1))
                    .map(|(a, b)| a.same_bits(b))
                    .unwrap_or(false);
                Some(Ok(Value::Int(eq as i32)))
            }

            // --- java.lang.String ---
            ("Ljava/lang/String;", "length") => {
                let s = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(Ok(Value::Int(s.chars().count() as i32)))
            }
            ("Ljava/lang/String;", "isEmpty") => {
                let s = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(Ok(Value::Int(s.is_empty() as i32)))
            }
            ("Ljava/lang/String;", "equals") => {
                let a = args.first().and_then(|v| vm.get_string(v));
                let b = args.get(1).and_then(|v| vm.get_string(v));
                Some(Ok(Value::Int((a.is_some() && a == b) as i32)))
            }
            ("Ljava/lang/String;", "equalsIgnoreCase") => {
                let a = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                let b = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(Ok(Value::Int(a.eq_ignore_ascii_case(&b) as i32)))
            }
            ("Ljava/lang/String;", "concat") => {
                let mut a = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                if let Some(b) = args.get(1).and_then(|v| vm.get_string(v)) {
                    a.push_str(&b);
                }
                Some(vm.new_string(a))
            }
            ("Ljava/lang/String;", "trim") => {
                let s = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(vm.new_string(s.trim().to_string()))
            }
            ("Ljava/lang/String;", "toUpperCase") => {
                let s = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(vm.new_string(s.to_uppercase()))
            }
            ("Ljava/lang/String;", "toLowerCase") => {
                let s = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(vm.new_string(s.to_lowercase()))
            }
            ("Ljava/lang/String;", "contains") => {
                let a = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                let b = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(Ok(Value::Int(a.contains(&b) as i32)))
            }
            ("Ljava/lang/String;", "startsWith") => {
                let a = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                let b = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(Ok(Value::Int(a.starts_with(&b) as i32)))
            }
            ("Ljava/lang/String;", "endsWith") => {
                let a = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                let b = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(Ok(Value::Int(a.ends_with(&b) as i32)))
            }
            ("Ljava/lang/String;", "valueOf") => {
                let txt = args
                    .first()
                    .map(|v| Self::value_to_display(vm, v))
                    .unwrap_or_default();
                Some(vm.new_string(txt))
            }

            // --- java.lang.StringBuilder ---
            ("Ljava/lang/StringBuilder;", "<init>") => {
                if let (Some(id), Some(s)) = (
                    args.first().and_then(|v| v.as_obj()),
                    args.get(1).and_then(|v| vm.get_string(v)),
                ) {
                    if let Some(obj) = vm.get_obj_mut(id) {
                        obj.kind = ObjKind::StringBuilder(s);
                    }
                }
                Some(Ok(Value::Void))
            }
            ("Ljava/lang/StringBuilder;", "append") => {
                let id = args.first().and_then(|v| v.as_obj());
                let part = args
                    .get(1)
                    .map(|v| Self::value_to_display(vm, v))
                    .unwrap_or_default();
                if let Some(oid) = id {
                    if let Some(obj) = vm.get_obj_mut(oid) {
                        if let ObjKind::StringBuilder(ref mut buf) = obj.kind {
                            buf.push_str(&part);
                        }
                    }
                    Some(Ok(Value::Obj(oid)))
                } else {
                    Some(Ok(Value::Null))
                }
            }
            ("Ljava/lang/StringBuilder;", "toString") => {
                let s = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(vm.new_string(s))
            }
            ("Ljava/lang/StringBuilder;", "length") => {
                let s = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(Ok(Value::Int(s.chars().count() as i32)))
            }

            // --- java.lang.Math ---
            ("Ljava/lang/Math;", "abs") => Some(Ok(Value::Int(
                args.first().map(|v| v.as_int().abs()).unwrap_or(0),
            ))),
            ("Ljava/lang/Math;", "max") => Some(Ok(Value::Int(
                args.first()
                    .zip(args.get(1))
                    .map(|(a, b)| a.as_int().max(b.as_int()))
                    .unwrap_or(0),
            ))),
            ("Ljava/lang/Math;", "min") => Some(Ok(Value::Int(
                args.first()
                    .zip(args.get(1))
                    .map(|(a, b)| a.as_int().min(b.as_int()))
                    .unwrap_or(0),
            ))),

            // --- java.lang.Integer ---
            ("Ljava/lang/Integer;", "parseInt") => {
                let s = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                Some(Ok(Value::Int(s.trim().parse::<i32>().unwrap_or(0))))
            }
            ("Ljava/lang/Integer;", "toString") => {
                Some(vm.new_string(args.first().map(|v| v.as_int()).unwrap_or(0).to_string()))
            }

            // --- java.lang.Thread ---
            ("Ljava/lang/Thread;", "currentThread") => Some(
                vm.alloc_obj("Ljava/lang/Thread;", ObjKind::Plain)
                    .map(Value::Obj),
            ),
            ("Ljava/lang/Thread;", "getName") => Some(vm.new_string("main".to_string())),

            // --- java.lang.System ---
            ("Ljava/lang/System;", "currentTimeMillis") => {
                let ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                Some(Ok(Value::Long(ms)))
            }
            ("Ljava/lang/System;", "nanoTime") => {
                Some(Ok(Value::Long(self.start_instant.elapsed().as_nanos() as i64)))
            }

            // --- java.util.ArrayList ---
            ("Ljava/util/ArrayList;", "<init>") => Some(Ok(Value::Void)),
            ("Ljava/util/ArrayList;", "add") => {
                if let (Some(oid), Some(val)) = (args.first().and_then(|v| v.as_obj()), args.get(1)) {
                    if let Some(obj) = vm.get_obj_mut(oid) {
                        if let ObjKind::List(ref mut vec) = obj.kind {
                            vec.push(val.clone());
                        }
                    }
                }
                Some(Ok(Value::Int(1)))
            }
            ("Ljava/util/ArrayList;", "get") => {
                let val = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|oid| vm.get_obj(oid))
                    .and_then(|o| match &o.kind {
                        ObjKind::List(vec) => {
                            let idx = args.get(1).map(|v| v.as_int()).unwrap_or(-1);
                            if idx >= 0 {
                                vec.get(idx as usize).cloned()
                            } else {
                                None
                            }
                        }
                        _ => None,
                    })
                    .unwrap_or(Value::Null);
                Some(Ok(val))
            }
            ("Ljava/util/ArrayList;", "size") => {
                let sz = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|oid| vm.get_obj(oid))
                    .map(|o| match &o.kind {
                        ObjKind::List(vec) => vec.len() as i32,
                        _ => 0,
                    })
                    .unwrap_or(0);
                Some(Ok(Value::Int(sz)))
            }

            // --- java.util.HashMap ---
            ("Ljava/util/HashMap;", "<init>") => Some(Ok(Value::Void)),
            ("Ljava/util/HashMap;", "put") => {
                let oid = args.first().and_then(|v| v.as_obj());
                let key = args.get(1).map(|v| Self::value_to_display(vm, v)).unwrap_or_default();
                let val = args.get(2).cloned().unwrap_or(Value::Null);
                if let Some(id) = oid {
                    if let Some(obj) = vm.get_obj_mut(id) {
                        if let ObjKind::Map(ref mut m) = obj.kind {
                            let prev = m.insert(key, val).unwrap_or(Value::Null);
                            return Some(Ok(prev));
                        }
                    }
                }
                Some(Ok(Value::Null))
            }
            ("Ljava/util/HashMap;", "get") => {
                let key = args.get(1).map(|v| Self::value_to_display(vm, v)).unwrap_or_default();
                let val = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::Map(m) => m.get(&key).cloned(),
                        _ => None,
                    })
                    .unwrap_or(Value::Null);
                Some(Ok(val))
            }
            ("Ljava/util/HashMap;", "size") => {
                let sz = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .map(|o| match &o.kind {
                        ObjKind::Map(m) => m.len() as i32,
                        _ => 0,
                    })
                    .unwrap_or(0);
                Some(Ok(Value::Int(sz)))
            }

            // --- java.io.File (sandboxed!) ---
            ("Ljava/io/File;", "<init>") => {
                if let Some(id) = args.first().and_then(|v| v.as_obj()) {
                    let p = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                    let safe = self.safe_sandbox_path(&p);
                    if let Some(obj) = vm.get_obj_mut(id) {
                        obj.kind = ObjKind::File(safe);
                    }
                }
                Some(Ok(Value::Void))
            }
            ("Ljava/io/File;", "exists") => {
                let ok = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .map(|o| match &o.kind {
                        ObjKind::File(p) => p.exists(),
                        _ => false,
                    })
                    .unwrap_or(false);
                Some(Ok(Value::Int(ok as i32)))
            }
            ("Ljava/io/File;", "getAbsolutePath") => {
                let p = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::File(p) => Some(p.display().to_string()),
                        _ => None,
                    })
                    .unwrap_or_default();
                Some(vm.new_string(p))
            }

            // --- android.util.Log ---
            ("Landroid/util/Log;", "v" | "d" | "i" | "w" | "e") => {
                let lvl = method_name.chars().next().unwrap_or('d').to_ascii_uppercase();
                let tag = args.first().and_then(|v| vm.get_string(v)).unwrap_or_default();
                let msg = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                self.push_log(lvl, tag, msg);
                Some(Ok(Value::Int(0)))
            }

            // --- android.os.Bundle ---
            ("Landroid/os/Bundle;", "<init>") => Some(Ok(Value::Void)),
            ("Landroid/os/Bundle;", "putString" | "putInt" | "putBoolean") => {
                let key = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                let val = args.get(2).cloned().unwrap_or(Value::Null);
                if let Some(id) = args.first().and_then(|v| v.as_obj()) {
                    if let Some(obj) = vm.get_obj_mut(id) {
                        if let ObjKind::Bundle(ref mut b) = obj.kind {
                            b.insert(key, val);
                        }
                    }
                }
                Some(Ok(Value::Void))
            }
            ("Landroid/os/Bundle;", "getString" | "getInt" | "getBoolean") => {
                let key = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                let default = args.get(2).cloned().unwrap_or(if method_name == "getString" {
                    Value::Null
                } else {
                    Value::Int(0)
                });
                let val = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::Bundle(b) => b.get(&key).cloned(),
                        _ => None,
                    })
                    .unwrap_or(default);
                Some(Ok(val))
            }

            // --- android.content.Intent ---
            ("Landroid/content/Intent;", "<init>") => {
                if let Some(id) = args.first().and_then(|v| v.as_obj()) {
                    let action = args.get(1).and_then(|v| vm.get_string(v));
                    if let Some(obj) = vm.get_obj_mut(id) {
                        obj.kind = ObjKind::Intent {
                            action,
                            component: None,
                            extras: HashMap::new(),
                        };
                    }
                }
                Some(Ok(Value::Void))
            }
            ("Landroid/content/Intent;", "putExtra") => {
                let key = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                let val = args.get(2).cloned().unwrap_or(Value::Null);
                if let Some(id) = args.first().and_then(|v| v.as_obj()) {
                    if let Some(obj) = vm.get_obj_mut(id) {
                        if let ObjKind::Intent { ref mut extras, .. } = obj.kind {
                            extras.insert(key, val);
                        }
                    }
                    return Some(Ok(Value::Obj(id)));
                }
                Some(Ok(Value::Null))
            }
            ("Landroid/content/Intent;", "getStringExtra") => {
                let key = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                let val = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::Intent { extras, .. } => extras.get(&key).cloned(),
                        _ => None,
                    })
                    .unwrap_or(Value::Null);
                Some(Ok(val))
            }

            // --- android.content.Context / android.app.Activity / AppCompatActivity ---
            (
                "Landroid/app/Activity;"
                | "Landroid/content/Context;"
                | "Landroidx/appcompat/app/AppCompatActivity;",
                "setContentView",
            ) => {
                if let Some(res_id) = args.get(1).map(|v| v.as_int() as u32) {
                    self.content_view_res_id = Some(res_id);
                }
                Some(Ok(Value::Void))
            }
            (
                "Landroid/app/Activity;"
                | "Landroid/content/Context;"
                | "Landroidx/appcompat/app/AppCompatActivity;",
                "getSharedPreferences",
            ) => {
                let name = args
                    .get(1)
                    .and_then(|v| vm.get_string(v))
                    .unwrap_or_else(|| "default".to_string());
                Some(
                    vm.alloc_obj(
                        "Landroid/content/SharedPreferences;",
                        ObjKind::SharedPrefs { name },
                    )
                    .map(Value::Obj),
                )
            }
            (
                "Landroid/app/Activity;"
                | "Landroid/content/Context;"
                | "Landroidx/appcompat/app/AppCompatActivity;",
                "getFilesDir",
            ) => Some(
                vm.alloc_obj(
                    "Ljava/io/File;",
                    ObjKind::File(self.sandbox_dir.join("files")),
                )
                .map(Value::Obj),
            ),
            (
                "Landroid/app/Activity;"
                | "Landroid/content/Context;"
                | "Landroidx/appcompat/app/AppCompatActivity;",
                "getCacheDir",
            ) => Some(
                vm.alloc_obj(
                    "Ljava/io/File;",
                    ObjKind::File(self.sandbox_dir.join("cache")),
                )
                .map(Value::Obj),
            ),
            (
                "Landroid/app/Activity;"
                | "Landroid/content/Context;"
                | "Landroidx/appcompat/app/AppCompatActivity;",
                "openOrCreateDatabase",
            ) => {
                let name = args
                    .get(1)
                    .and_then(|v| vm.get_string(v))
                    .unwrap_or_else(|| "app.db".to_string());
                let path = self.db_path(&name);
                let res = (|| -> Result<Value, VmError> {
                    let api = self.ensure_sqlite()?;
                    let db = SqliteDb::open(api, &path).map_err(VmError::HostError)?;
                    let handle = self.sqlite_dbs.len();
                    self.sqlite_dbs.push(Some(db));
                    Ok(Value::Obj(vm.alloc_obj(
                        "Landroid/database/sqlite/SQLiteDatabase;",
                        ObjKind::SqliteDb { handle, path },
                    )?))
                })();
                Some(res)
            }
            (
                "Landroid/app/Activity;"
                | "Landroid/content/Context;"
                | "Landroidx/appcompat/app/AppCompatActivity;",
                "finish",
            ) => {
                self.finished = true;
                Some(Ok(Value::Void))
            }
            (
                "Landroid/app/Activity;"
                | "Landroid/content/Context;"
                | "Landroidx/appcompat/app/AppCompatActivity;",
                "startActivity",
            ) => {
                let label = args
                    .get(1)
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .map(|o| match &o.kind {
                        ObjKind::Intent {
                            action, component, ..
                        } => component
                            .clone()
                            .or_else(|| action.clone())
                            .unwrap_or_else(|| "Intent".into()),
                        _ => "Intent".into(),
                    })
                    .unwrap_or_else(|| "Intent".into());
                self.started_activities.push(label);
                Some(Ok(Value::Void))
            }
            ("Landroidx/appcompat/app/AppCompatActivity;", "onCreate")
            | ("Landroid/app/Activity;", "onCreate") => Some(Ok(Value::Void)),

            // --- android.content.SharedPreferences ---
            ("Landroid/content/SharedPreferences;", "edit") => {
                let pname = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::SharedPrefs { name } => Some(name.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| "default".to_string());
                Some(
                    vm.alloc_obj(
                        "Landroid/content/SharedPreferences$Editor;",
                        ObjKind::SharedPrefsEditor {
                            prefs_name: pname,
                            pending: Vec::new(),
                            clear: false,
                        },
                    )
                    .map(Value::Obj),
                )
            }
            ("Landroid/content/SharedPreferences;", "getString") => {
                let pname = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::SharedPrefs { name } => Some(name.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| "default".to_string());
                let key = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                let default = args.get(2).cloned().unwrap_or(Value::Null);
                let map = self.load_prefs(&pname);
                match map.get(&key).and_then(|v| v.as_str()) {
                    Some(s) => Some(vm.new_string(s.to_string())),
                    None => Some(Ok(default)),
                }
            }
            ("Landroid/content/SharedPreferences;", "getInt") => {
                let pname = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::SharedPrefs { name } => Some(name.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| "default".to_string());
                let key = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                let def = args.get(2).map(|v| v.as_int()).unwrap_or(0);
                let map = self.load_prefs(&pname);
                let v = map.get(&key).and_then(|j| j.as_i64()).map(|n| n as i32).unwrap_or(def);
                Some(Ok(Value::Int(v)))
            }
            ("Landroid/content/SharedPreferences;", "getBoolean") => {
                let pname = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::SharedPrefs { name } => Some(name.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| "default".to_string());
                let key = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                let def = args.get(2).map(|v| v.as_int() != 0).unwrap_or(false);
                let map = self.load_prefs(&pname);
                let v = map.get(&key).and_then(|j| j.as_bool()).unwrap_or(def);
                Some(Ok(Value::Int(v as i32)))
            }

            // --- SharedPreferences$Editor ---
            (
                "Landroid/content/SharedPreferences$Editor;",
                "putString" | "putInt" | "putBoolean",
            ) => {
                let oid = args.first().and_then(|v| v.as_obj());
                let key = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                let val = args.get(2).cloned().unwrap_or(Value::Null);
                if let Some(id) = oid {
                    if let Some(obj) = vm.get_obj_mut(id) {
                        if let ObjKind::SharedPrefsEditor {
                            ref mut pending, ..
                        } = obj.kind
                        {
                            pending.push((key, Some(val)));
                        }
                    }
                    return Some(Ok(Value::Obj(id)));
                }
                Some(Ok(Value::Null))
            }
            ("Landroid/content/SharedPreferences$Editor;", "remove") => {
                let oid = args.first().and_then(|v| v.as_obj());
                let key = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                if let Some(id) = oid {
                    if let Some(obj) = vm.get_obj_mut(id) {
                        if let ObjKind::SharedPrefsEditor {
                            ref mut pending, ..
                        } = obj.kind
                        {
                            pending.push((key, None));
                        }
                    }
                    return Some(Ok(Value::Obj(id)));
                }
                Some(Ok(Value::Null))
            }
            ("Landroid/content/SharedPreferences$Editor;", "clear") => {
                if let Some(id) = args.first().and_then(|v| v.as_obj()) {
                    if let Some(obj) = vm.get_obj_mut(id) {
                        if let ObjKind::SharedPrefsEditor { ref mut clear, .. } = obj.kind {
                            *clear = true;
                        }
                    }
                    return Some(Ok(Value::Obj(id)));
                }
                Some(Ok(Value::Null))
            }
            ("Landroid/content/SharedPreferences$Editor;", "apply" | "commit") => {
                let res = (|| -> Result<Value, VmError> {
                    let Some(id) = args.first().and_then(|v| v.as_obj()) else {
                        return Ok(Value::Int(0));
                    };
                    let (pname, pending, do_clear) = match vm.get_obj(id).map(|o| &o.kind) {
                        Some(ObjKind::SharedPrefsEditor {
                            prefs_name,
                            pending,
                            clear,
                        }) => (prefs_name.clone(), pending.clone(), *clear),
                        _ => return Ok(Value::Int(0)),
                    };
                    let mut map = if do_clear {
                        JsonMap::new()
                    } else {
                        self.load_prefs(&pname)
                    };
                    for (k, maybe_v) in pending {
                        match maybe_v {
                            None => {
                                map.remove(&k);
                            }
                            Some(Value::Int(i)) => {
                                map.insert(k, JsonValue::Number(i.into()));
                            }
                            Some(v) => {
                                if let Some(s) = vm.get_string(&v) {
                                    map.insert(k, JsonValue::String(s));
                                }
                            }
                        }
                    }
                    self.save_prefs(&pname, &map)?;
                    Ok(if method_name == "commit" {
                        Value::Int(1)
                    } else {
                        Value::Void
                    })
                })();
                Some(res)
            }

            // --- android.widget.Toast ---
            ("Landroid/widget/Toast;", "makeText") => {
                let text = args
                    .get(1)
                    .map(|v| Self::value_to_display(vm, v))
                    .unwrap_or_default();
                Some(
                    vm.alloc_obj("Landroid/widget/Toast;", ObjKind::Toast { text })
                        .map(Value::Obj),
                )
            }
            ("Landroid/widget/Toast;", "show") => {
                if let Some(txt) = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::Toast { text } => Some(text.clone()),
                        _ => None,
                    })
                {
                    self.toasts.push(txt);
                }
                Some(Ok(Value::Void))
            }

            // --- android.database.sqlite.SQLiteDatabase (real winsqlite3.dll!) ---
            ("Landroid/database/sqlite/SQLiteDatabase;", "execSQL") => {
                let res = (|| -> Result<Value, VmError> {
                    let handle = args
                        .first()
                        .and_then(|v| v.as_obj())
                        .and_then(|id| vm.get_obj(id))
                        .and_then(|o| match &o.kind {
                            ObjKind::SqliteDb { handle, .. } => Some(*handle),
                            _ => None,
                        })
                        .ok_or_else(|| VmError::NullPointer("SQLiteDatabase closed".into()))?;
                    let sql = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                    let api = self.sqlite_api.as_ref().ok_or_else(|| VmError::HostError("winsqlite3 unavailable".into()))?;
                    let db = self
                        .sqlite_dbs
                        .get(handle)
                        .and_then(|s| s.as_ref())
                        .ok_or_else(|| VmError::HostError("db handle invalid".into()))?;
                    db.exec(api, &sql).map_err(VmError::HostError)?;
                    Ok(Value::Void)
                })();
                Some(res)
            }
            ("Landroid/database/sqlite/SQLiteDatabase;", "rawQuery") => {
                let res = (|| -> Result<Value, VmError> {
                    let handle = args
                        .first()
                        .and_then(|v| v.as_obj())
                        .and_then(|id| vm.get_obj(id))
                        .and_then(|o| match &o.kind {
                            ObjKind::SqliteDb { handle, .. } => Some(*handle),
                            _ => None,
                        })
                        .ok_or_else(|| VmError::NullPointer("SQLiteDatabase closed".into()))?;
                    let sql = args.get(1).and_then(|v| vm.get_string(v)).unwrap_or_default();
                    let api = self.sqlite_api.as_ref().ok_or_else(|| VmError::HostError("winsqlite3 unavailable".into()))?;
                    let db = self
                        .sqlite_dbs
                        .get(handle)
                        .and_then(|s| s.as_ref())
                        .ok_or_else(|| VmError::HostError("db handle invalid".into()))?;
                    let (columns, rows) = db.query(api, &sql).map_err(VmError::HostError)?;
                    Ok(Value::Obj(vm.alloc_obj(
                        "Landroid/database/Cursor;",
                        ObjKind::Cursor {
                            columns,
                            rows,
                            pos: -1,
                        },
                    )?))
                })();
                Some(res)
            }
            ("Landroid/database/sqlite/SQLiteDatabase;", "close") => {
                if let Some(handle) = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::SqliteDb { handle, .. } => Some(*handle),
                        _ => None,
                    })
                {
                    if let (Some(api), Some(slot)) = (&self.sqlite_api, self.sqlite_dbs.get_mut(handle)) {
                        if let Some(db) = slot.take() {
                            db.close(api);
                        }
                    }
                }
                Some(Ok(Value::Void))
            }

            // --- android.database.Cursor ---
            ("Landroid/database/Cursor;", "moveToNext") => {
                let ok = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj_mut(id))
                    .map(|o| match &mut o.kind {
                        ObjKind::Cursor { rows, pos, .. } => {
                            let next = *pos + 1;
                            if (next as usize) < rows.len() {
                                *pos = next;
                                true
                            } else {
                                false
                            }
                        }
                        _ => false,
                    })
                    .unwrap_or(false);
                Some(Ok(Value::Int(ok as i32)))
            }
            ("Landroid/database/Cursor;", "getString") => {
                let col = args.get(1).map(|v| v.as_int()).unwrap_or(0) as usize;
                let txt = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::Cursor { rows, pos, .. } if *pos >= 0 => {
                            rows.get(*pos as usize)?.get(col)?.clone()
                        }
                        _ => None,
                    });
                match txt {
                    Some(s) => Some(vm.new_string(s)),
                    None => Some(Ok(Value::Null)),
                }
            }
            ("Landroid/database/Cursor;", "getInt") => {
                let col = args.get(1).map(|v| v.as_int()).unwrap_or(0) as usize;
                let n = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::Cursor { rows, pos, .. } if *pos >= 0 => {
                            rows.get(*pos as usize)?.get(col)?.as_ref()?.parse::<i32>().ok()
                        }
                        _ => None,
                    })
                    .unwrap_or(0);
                Some(Ok(Value::Int(n)))
            }
            ("Landroid/database/Cursor;", "getCount") => {
                let n = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .map(|o| match &o.kind {
                        ObjKind::Cursor { rows, .. } => rows.len() as i32,
                        _ => 0,
                    })
                    .unwrap_or(0);
                Some(Ok(Value::Int(n)))
            }
            ("Landroid/database/Cursor;", "close") => Some(Ok(Value::Void)),

            // ---- Thread / StackTraceElement (unblocks Kotlin & SuperFreezZ startup) ----
            ("Ljava/lang/Thread;", "getStackTrace") => {
                let elem = vm.alloc_obj("Ljava/lang/StackTraceElement;", ObjKind::Plain);
                match elem {
                    Ok(eid) => match vm.alloc_obj(
                        "[Ljava/lang/StackTraceElement;",
                        ObjKind::Array(vec![Value::Obj(eid)]),
                    ) {
                        Ok(aid) => Some(Ok(Value::Obj(aid))),
                        Err(e) => Some(Err(e)),
                    },
                    Err(e) => Some(Err(e)),
                }
            }
            ("Ljava/lang/StackTraceElement;", "getClassName") => {
                Some(vm.new_string("apvm.Main".to_string()))
            }
            ("Ljava/lang/StackTraceElement;", "getMethodName") => {
                Some(vm.new_string("onCreate".to_string()))
            }
            ("Ljava/lang/StackTraceElement;", "getFileName") => {
                Some(vm.new_string("Main.kt".to_string()))
            }
            ("Ljava/lang/StackTraceElement;", "getLineNumber") => Some(Ok(Value::Int(1))),

            // ---- String.format (common %s, %d, %f, %x, %%) ----
            ("Ljava/lang/String;", "format") => {
                let (fmt_idx, arr_idx) = if args.len() >= 3 { (1, 2) } else { (0, 1) };
                let fmt_str = args
                    .get(fmt_idx)
                    .and_then(|v| vm.get_string(v))
                    .unwrap_or_default();
                let fmt_args: Vec<Value> = args
                    .get(arr_idx)
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::Array(v) => Some(v.clone()),
                        _ => None,
                    })
                    .unwrap_or_default();
                let mut out = String::new();
                let mut ai = 0usize;
                let mut chars = fmt_str.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '%' {
                        match chars.next() {
                            Some('%') => out.push('%'),
                            Some('s') | Some('S') => {
                                if let Some(v) = fmt_args.get(ai) {
                                    out.push_str(&Self::value_to_display(vm, v));
                                }
                                ai += 1;
                            }
                            Some('d') | Some('i') => {
                                if let Some(v) = fmt_args.get(ai) {
                                    out.push_str(&v.as_long().to_string());
                                }
                                ai += 1;
                            }
                            Some('x') => {
                                if let Some(v) = fmt_args.get(ai) {
                                    out.push_str(&format!("{:x}", v.as_long()));
                                }
                                ai += 1;
                            }
                            Some('X') => {
                                if let Some(v) = fmt_args.get(ai) {
                                    out.push_str(&format!("{:X}", v.as_long()));
                                }
                                ai += 1;
                            }
                            Some('f') => {
                                if let Some(v) = fmt_args.get(ai) {
                                    out.push_str(&format!("{:.2}", v.as_double()));
                                }
                                ai += 1;
                            }
                            Some(other) => {
                                out.push('%');
                                out.push(other);
                            }
                            None => out.push('%'),
                        }
                    } else {
                        out.push(c);
                    }
                }
                Some(vm.new_string(out))
            }

            // ---- Kotlin Intrinsics shims ----
            ("Lkotlin/jvm/internal/Intrinsics;", "checkNotNullParameter")
            | ("Lkotlin/jvm/internal/Intrinsics;", "checkParameterIsNotNull")
            | ("Lkotlin/jvm/internal/Intrinsics;", "checkNotNullExpressionValue")
            | ("Lkotlin/jvm/internal/Intrinsics;", "checkExpressionValueIsNotNull")
            | ("Lkotlin/jvm/internal/Intrinsics;", "checkNotNull") => Some(Ok(Value::Void)),
            ("Lkotlin/jvm/internal/Intrinsics;", "areEqual") => {
                let eq = match (args.first(), args.get(1)) {
                    (Some(a), Some(b)) => match (vm.get_string(a), vm.get_string(b)) {
                        (Some(sa), Some(sb)) => sa == sb,
                        _ => a.same_bits(b),
                    },
                    _ => false,
                };
                Some(Ok(Value::Int(eq as i32)))
            }
            ("Lkotlin/jvm/internal/Intrinsics;", "throwUninitializedPropertyAccessException")
            | ("Lkotlin/jvm/internal/Intrinsics;", "throwNpe") => {
                let msg = args
                    .first()
                    .and_then(|v| vm.get_string(v))
                    .unwrap_or_else(|| "Kotlin null/uninitialized".to_string());
                Some(Err(VmError::NullPointer(msg)))
            }

            // ---- Collections / Arrays / HashSet / LinkedHashMap / ByteArrayOutputStream ----
            ("Ljava/util/Collections;", "emptyList") => {
                Some(vm.alloc_obj("Ljava/util/ArrayList;", ObjKind::List(Vec::new())).map(Value::Obj))
            }
            ("Ljava/util/Collections;", "emptyMap") => {
                Some(vm.alloc_obj("Ljava/util/HashMap;", ObjKind::Map(HashMap::new())).map(Value::Obj))
            }
            ("Ljava/util/Collections;", "singletonList") => {
                let v = args.first().cloned().into_iter().collect();
                Some(vm.alloc_obj("Ljava/util/ArrayList;", ObjKind::List(v)).map(Value::Obj))
            }
            ("Ljava/util/Arrays;", "asList") => {
                let v = args
                    .first()
                    .and_then(|a| a.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::Array(elems) => Some(elems.clone()),
                        _ => None,
                    })
                    .unwrap_or_default();
                Some(vm.alloc_obj("Ljava/util/ArrayList;", ObjKind::List(v)).map(Value::Obj))
            }
            ("Ljava/util/LinkedHashMap;", "<init>") | ("Ljava/util/HashSet;", "<init>") => {
                if let Some(id) = args.first().and_then(|v| v.as_obj()) {
                    if let Some(obj) = vm.get_obj_mut(id) {
                        if class_desc.contains("HashSet") {
                            obj.kind = ObjKind::List(Vec::new());
                        } else {
                            obj.kind = ObjKind::Map(HashMap::new());
                        }
                    }
                }
                Some(Ok(Value::Void))
            }
            ("Ljava/util/HashSet;", "add") => {
                let item = args.get(1).cloned().unwrap_or(Value::Null);
                let mut added = false;
                if let Some(id) = args.first().and_then(|v| v.as_obj()) {
                    let s_item = vm.get_string(&item);
                    if let Some(obj) = vm.get_obj_mut(id) {
                        if let ObjKind::List(ref mut list) = obj.kind {
                            let exists = list.iter().any(|e| e.same_bits(&item));
                            if !exists || s_item.is_some() {
                                list.push(item);
                                added = true;
                            }
                        }
                    }
                }
                Some(Ok(Value::Int(added as i32)))
            }
            ("Ljava/util/HashSet;", "size") => {
                let n = args
                    .first()
                    .and_then(|v| v.as_obj())
                    .and_then(|id| vm.get_obj(id))
                    .and_then(|o| match &o.kind {
                        ObjKind::List(l) => Some(l.len() as i32),
                        _ => None,
                    })
                    .unwrap_or(0);
                Some(Ok(Value::Int(n)))
            }

            // ---- Android Resources / Activity / AppCompatActivity convenience shims ----
            ("Landroid/content/res/Resources;", "getString") => {
                let rid = args.get(1).map(|v| v.as_int() as u32).unwrap_or(0);
                let s = self
                    .resources
                    .as_ref()
                    .and_then(|t| t.resolve_string(rid))
                    .unwrap_or_default();
                Some(vm.new_string(s))
            }
            ("Landroid/content/res/Resources;", "getColor") => Some(Ok(Value::Int(0xFF11_1318u32 as i32))),
            ("Landroid/content/res/Resources;", "getDimension") => Some(Ok(Value::Float(16.0))),
            ("Landroid/app/Activity;", "getResources")
            | ("Landroidx/appcompat/app/AppCompatActivity;", "getResources")
            | ("Landroid/content/Context;", "getResources") => {
                Some(vm.alloc_obj("Landroid/content/res/Resources;", ObjKind::Plain).map(Value::Obj))
            }
            ("Landroid/app/Activity;", "findViewById")
            | ("Landroidx/appcompat/app/AppCompatActivity;", "findViewById") => {
                Some(Ok(Value::Null))
            }
            ("Landroidx/appcompat/app/AppCompatActivity;", "setSupportActionBar")
            | ("Landroidx/appcompat/app/AppCompatActivity;", "setTitle")
            | ("Landroid/app/Activity;", "setTitle") => Some(Ok(Value::Void)),
            ("Landroidx/appcompat/app/AppCompatActivity;", "getSupportActionBar") => {
                Some(Ok(Value::Null))
            }

            _ => {
                // Keep unused parameter quiet while preserving proto for future overload matching
                let _ = proto;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apvm_dex::DexFile;

    /// Builds a minimal DEX 035 containing a single class with custom bytecode.
    fn build_dex(
        strings: &[&str],
        types: &[&str],
        protos: &[(u32, &[u16])],
        methods: &[(u16, u16, u32)],
        class_idx: u32,
        super_idx: u32,
        regs: u16,
        ins: u16,
        outs: u16,
        insns: &[u16],
        method_name_idx_for_def: u32,
    ) -> DexFile {
        let mut buf = vec![0u8; 112];
        buf[0..8].copy_from_slice(b"dex\n035\0");
        buf[40..44].copy_from_slice(&0x1234_5678u32.to_le_bytes());

        // strings
        let s_off = buf.len() as u32;
        buf.extend_from_slice(&vec![0u8; strings.len() * 4]);
        for (i, s) in strings.iter().enumerate() {
            let entry_off = buf.len() as u32;
            buf.push(s.chars().count() as u8);
            buf.extend_from_slice(s.as_bytes());
            buf.push(0);
            let slot = s_off as usize + i * 4;
            buf[slot..slot + 4].copy_from_slice(&entry_off.to_le_bytes());
        }
        while buf.len() % 4 != 0 {
            buf.push(0);
        }

        // types
        let t_off = buf.len() as u32;
        for t in types {
            let si = strings.iter().position(|x| x == t).unwrap() as u32;
            buf.extend_from_slice(&si.to_le_bytes());
        }

        // type_lists for protos with params
        let mut param_offs = Vec::new();
        for &(_ret, params) in protos {
            if params.is_empty() {
                param_offs.push(0u32);
            } else {
                let off = buf.len() as u32;
                buf.extend_from_slice(&(params.len() as u32).to_le_bytes());
                for p in params {
                    buf.extend_from_slice(&p.to_le_bytes());
                }
                while buf.len() % 4 != 0 {
                    buf.push(0);
                }
                param_offs.push(off);
            }
        }

        // protos
        let p_off = buf.len() as u32;
        for (i, &(ret, _params)) in protos.iter().enumerate() {
            buf.extend_from_slice(&0u32.to_le_bytes());
            buf.extend_from_slice(&ret.to_le_bytes());
            buf.extend_from_slice(&param_offs[i].to_le_bytes());
        }

        // methods
        let m_off = buf.len() as u32;
        for &(ci, pi, ni) in methods {
            buf.extend_from_slice(&ci.to_le_bytes());
            buf.extend_from_slice(&pi.to_le_bytes());
            buf.extend_from_slice(&ni.to_le_bytes());
        }

        // code_item
        let code_off = buf.len() as u32;
        buf.extend_from_slice(&regs.to_le_bytes());
        buf.extend_from_slice(&ins.to_le_bytes());
        buf.extend_from_slice(&outs.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&(insns.len() as u32).to_le_bytes());
        for w in insns {
            buf.extend_from_slice(&w.to_le_bytes());
        }
        while buf.len() % 4 != 0 {
            buf.push(0);
        }

        // class_data_item (1 virtual method)
        let cd_off = buf.len() as u32;
        buf.extend_from_slice(&[0, 0, 0, 1]);
        for mut x in [method_name_idx_for_def, 1u32, code_off] {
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
        }
        while buf.len() % 4 != 0 {
            buf.push(0);
        }

        let c_off = buf.len() as u32;
        buf.extend_from_slice(&class_idx.to_le_bytes());
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&super_idx.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&u32::MAX.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&cd_off.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());

        let fsz = buf.len() as u32;
        buf[32..36].copy_from_slice(&fsz.to_le_bytes());
        buf[56..60].copy_from_slice(&(strings.len() as u32).to_le_bytes());
        buf[60..64].copy_from_slice(&s_off.to_le_bytes());
        buf[64..68].copy_from_slice(&(types.len() as u32).to_le_bytes());
        buf[68..72].copy_from_slice(&t_off.to_le_bytes());
        buf[72..76].copy_from_slice(&(protos.len() as u32).to_le_bytes());
        buf[76..80].copy_from_slice(&p_off.to_le_bytes());
        buf[88..92].copy_from_slice(&(methods.len() as u32).to_le_bytes());
        buf[92..96].copy_from_slice(&m_off.to_le_bytes());
        buf[96..100].copy_from_slice(&1u32.to_le_bytes());
        buf[100..104].copy_from_slice(&c_off.to_le_bytes());

        DexFile::parse(buf).unwrap()
    }

    #[test]
    fn fixture_hello_activity_logs_and_sets_content_view() {
        // Test: MainActivity.onCreate(Bundle) -> Log.i("APVM", "Hello!"); setContentView(0x7f0b0001);
        let strings = [
            "V",
            "I",
            "Ljava/lang/String;",
            "Landroid/os/Bundle;",
            "Landroid/util/Log;",
            "Landroid/app/Activity;",
            "Lcom/example/Hello;",
            "onCreate",
            "i",
            "setContentView",
            "APVM",
            "Hello from Dalvik!",
        ];
        let types = [
            "V",
            "I",
            "Ljava/lang/String;",
            "Landroid/os/Bundle;",
            "Landroid/util/Log;",
            "Landroid/app/Activity;",
            "Lcom/example/Hello;",
        ];
        // proto 0: (Bundle)V, proto 1: (String, String)I, proto 2: (I)V
        let protos = [(0, &[3u16][..]), (1, &[2u16, 2u16][..]), (0, &[1u16][..])];
        // method 0: Hello.onCreate, method 1: Log.i, method 2: Activity.setContentView
        let methods = [(6, 0, 7), (4, 1, 8), (5, 2, 9)];
        let insns = [
            0x001a, 10, // const-string v0, "APVM"
            0x011a, 11, // const-string v1, "Hello from Dalvik!"
            0x2071, 1, 0x0010, // invoke-static {v0, v1}, Log.i
            0x0014, 0x0001, 0x7f0b, // const v0, 0x7f0b0001
            0x206e, 2, 0x0002, // invoke-virtual {v2, v0}, Activity.setContentView
            0x000e, // return-void
        ];
        let dex = build_dex(&strings, &types, &protos, &methods, 6, 5, 4, 2, 2, &insns, 0);
        let dir = std::env::temp_dir().join("apvm_fw_test_hello");
        let _ = fs::remove_dir_all(&dir);
        let mut fw = AndroidFramework::new("com.example.hello".into(), dir.clone(), None);
        let mut vm = DalvikVm::new(vec![dex], 16);
        let act = vm.alloc_obj("Lcom/example/Hello;", ObjKind::Plain).unwrap();
        vm.invoke(
            &mut fw,
            "Lcom/example/Hello;",
            "onCreate",
            "(Landroid/os/Bundle;)V",
            false,
            true,
            vec![Value::Obj(act), Value::Null],
        )
        .unwrap();
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(fw.content_view_res_id, Some(0x7f0b_0001));
        assert_eq!(fw.logs.len(), 1);
        assert_eq!(fw.logs[0].tag, "APVM");
        assert_eq!(fw.logs[0].message, "Hello from Dalvik!");
    }

    #[test]
    fn fixture_counter_loop_arithmetic() {
        // Test: sum 1..=5 in Dalvik bytecode using add-int/lit8 + if-le branch -> returns 15
        let strings = ["I", "Lcom/example/Counter;", "sumFive"];
        let types = ["I", "Lcom/example/Counter;"];
        let protos = [(0, &[][..])];
        let methods = [(1, 0, 2)];
        let insns = [
            0x0012, // 0: const/4 v0, 0 (sum)
            0x1112, // 1: const/4 v1, 1 (i)
            0x5212, // 2: const/4 v2, 5 (limit)
            0x2136, 0x0005, // 3: if-gt v1, v2, :0008 (exit)
            0x10b0, // 5: add-int/2addr v0, v1
            0x01d8, 0x0101, // 6: add-int/lit8 v1, v1, 1
            0xfb28, // 8 (actually pc=8): goto -5 -> pc=3! Wait check: 8 - 5 = 3
            0x000f, // 9: return v0
        ];
        // Note: 0x0005 relative from pc=3 -> pc=8 is `0x000f`!
        let mut fixed = insns;
        fixed[4] = 0x0006; // pc 3 + 6 = 9 (return v0)
        let dex = build_dex(&strings, &types, &protos, &methods, 1, u32::MAX, 4, 1, 0, &fixed, 0);
        let dir = std::env::temp_dir().join("apvm_fw_test_counter");
        let mut fw = AndroidFramework::new("com.example.counter".into(), dir.clone(), None);
        let mut vm = DalvikVm::new(vec![dex], 16);
        let obj = vm.alloc_obj("Lcom/example/Counter;", ObjKind::Plain).unwrap();
        let ret = vm
            .invoke(
                &mut fw,
                "Lcom/example/Counter;",
                "sumFive",
                "()I",
                false,
                true,
                vec![Value::Obj(obj)],
            )
            .unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(ret.as_int(), 15);
    }

    #[test]
    fn fixture_shared_prefs_persists_across_vm_restarts() {
        let dir = std::env::temp_dir().join("apvm_fw_test_prefs");
        let _ = fs::remove_dir_all(&dir);

        // Session 1: write "score"=42 and "user"="Nooh"
        {
            let mut fw = AndroidFramework::new("com.example.prefs".into(), dir.clone(), None);
            let mut vm = DalvikVm::new(vec![], 16);
            let act = vm.alloc_obj("Landroid/app/Activity;", ObjKind::Plain).unwrap();
            let pname = vm.new_string("app_cfg".into()).unwrap();
            let prefs = vm
                .invoke(&mut fw, "Landroid/app/Activity;", "getSharedPreferences", "(Ljava/lang/String;I)Landroid/content/SharedPreferences;", false, true, vec![Value::Obj(act), pname, Value::Int(0)])
                .unwrap();
            let ed = vm
                .invoke(&mut fw, "Landroid/content/SharedPreferences;", "edit", "()Landroid/content/SharedPreferences$Editor;", false, true, vec![prefs])
                .unwrap();
            let k1 = vm.new_string("score".into()).unwrap();
            vm.invoke(&mut fw, "Landroid/content/SharedPreferences$Editor;", "putInt", "(Ljava/lang/String;I)Landroid/content/SharedPreferences$Editor;", false, true, vec![ed.clone(), k1, Value::Int(42)]).unwrap();
            let k2 = vm.new_string("mode".into()).unwrap();
            let v2 = vm.new_string("dark".into()).unwrap();
            vm.invoke(&mut fw, "Landroid/content/SharedPreferences$Editor;", "putString", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;", false, true, vec![ed.clone(), k2, v2]).unwrap();
            vm.invoke(&mut fw, "Landroid/content/SharedPreferences$Editor;", "commit", "()Z", false, true, vec![ed]).unwrap();
        }

        // Session 2: brand new VM & framework reads persisted JSON
        {
            let mut fw = AndroidFramework::new("com.example.prefs".into(), dir.clone(), None);
            let mut vm = DalvikVm::new(vec![], 16);
            let act = vm.alloc_obj("Landroid/app/Activity;", ObjKind::Plain).unwrap();
            let pname = vm.new_string("app_cfg".into()).unwrap();
            let prefs = vm
                .invoke(&mut fw, "Landroid/app/Activity;", "getSharedPreferences", "(Ljava/lang/String;I)Landroid/content/SharedPreferences;", false, true, vec![Value::Obj(act), pname, Value::Int(0)])
                .unwrap();
            let k1 = vm.new_string("score".into()).unwrap();
            let score = vm
                .invoke(&mut fw, "Landroid/content/SharedPreferences;", "getInt", "(Ljava/lang/String;I)I", false, true, vec![prefs.clone(), k1, Value::Int(0)])
                .unwrap();
            let k2 = vm.new_string("mode".into()).unwrap();
            let mode = vm
                .invoke(&mut fw, "Landroid/content/SharedPreferences;", "getString", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", false, true, vec![prefs, k2, Value::Null])
                .unwrap();
            assert_eq!(score.as_int(), 42);
            assert_eq!(vm.get_string(&mode).as_deref(), Some("dark"));
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn fixture_sqlite_via_winsqlite3() {
        let dir = std::env::temp_dir().join("apvm_fw_test_sqlite");
        let _ = fs::remove_dir_all(&dir);

        let mut fw = AndroidFramework::new("com.example.db".into(), dir.clone(), None);
        let mut vm = DalvikVm::new(vec![], 16);
        let act = vm.alloc_obj("Landroid/app/Activity;", ObjKind::Plain).unwrap();
        let dbname = vm.new_string("notes.db".into()).unwrap();
        let db = vm
            .invoke(&mut fw, "Landroid/app/Activity;", "openOrCreateDatabase", "(Ljava/lang/String;ILjava/lang/Object;)Landroid/database/sqlite/SQLiteDatabase;", false, true, vec![Value::Obj(act), dbname, Value::Int(0), Value::Null])
            .unwrap();
        let s1 = vm.new_string("CREATE TABLE notes (id INT, body TEXT);".into()).unwrap();
        vm.invoke(&mut fw, "Landroid/database/sqlite/SQLiteDatabase;", "execSQL", "(Ljava/lang/String;)V", false, true, vec![db.clone(), s1]).unwrap();
        let s2 = vm.new_string("INSERT INTO notes VALUES (7, 'APVM rocks');".into()).unwrap();
        vm.invoke(&mut fw, "Landroid/database/sqlite/SQLiteDatabase;", "execSQL", "(Ljava/lang/String;)V", false, true, vec![db.clone(), s2]).unwrap();
        let s3 = vm.new_string("SELECT id, body FROM notes;".into()).unwrap();
        let cur = vm.invoke(&mut fw, "Landroid/database/sqlite/SQLiteDatabase;", "rawQuery", "(Ljava/lang/String;[Ljava/lang/String;)Landroid/database/Cursor;", false, true, vec![db.clone(), s3, Value::Null]).unwrap();
        let moved = vm.invoke(&mut fw, "Landroid/database/Cursor;", "moveToNext", "()Z", false, true, vec![cur.clone()]).unwrap();
        assert_eq!(moved.as_int(), 1);
        let id_val = vm.invoke(&mut fw, "Landroid/database/Cursor;", "getInt", "(I)I", false, true, vec![cur.clone(), Value::Int(0)]).unwrap();
        let body_val = vm.invoke(&mut fw, "Landroid/database/Cursor;", "getString", "(I)Ljava/lang/String;", false, true, vec![cur.clone(), Value::Int(1)]).unwrap();
        assert_eq!(id_val.as_int(), 7);
        assert_eq!(vm.get_string(&body_val).as_deref(), Some("APVM rocks"));
        vm.invoke(&mut fw, "Landroid/database/sqlite/SQLiteDatabase;", "close", "()V", false, true, vec![db]).unwrap();

        let _ = fs::remove_dir_all(&dir);
    }
}
