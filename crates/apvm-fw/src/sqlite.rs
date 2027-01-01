//! Zero-bloat runtime FFI wrapper around Windows' built-in `winsqlite3.dll`.
//! No external crates, no bundled C compilation, 0 KB added to `apvm.exe`.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;
use std::ptr;

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;

type OpenFn = unsafe extern "C" fn(*const c_char, *mut *mut c_void) -> c_int;
type CloseFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type ExecFn = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    Option<unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int>,
    *mut c_void,
    *mut *mut c_char,
) -> c_int;
type PrepareFn = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    c_int,
    *mut *mut c_void,
    *mut *const c_char,
) -> c_int;
type StepFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type FinalizeFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type ColumnCountFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type ColumnNameFn = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;
type ColumnTextFn = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;
type ErrmsgFn = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type FreeFn = unsafe extern "C" fn(*mut c_void);

#[cfg(windows)]
extern "system" {
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

pub struct SqliteApi {
    open: OpenFn,
    close: CloseFn,
    exec: ExecFn,
    prepare_v2: PrepareFn,
    step: StepFn,
    finalize: FinalizeFn,
    column_count: ColumnCountFn,
    column_name: ColumnNameFn,
    column_text: ColumnTextFn,
    errmsg: ErrmsgFn,
    free: FreeFn,
}

#[cfg(windows)]
unsafe fn load_sym<T: Copy>(lib: *mut c_void, name: &str) -> Result<T, String> {
    let c = CString::new(name).map_err(|e| e.to_string())?;
    let p = GetProcAddress(lib, c.as_ptr());
    if p.is_null() {
        return Err(format!("missing symbol {name} in winsqlite3.dll"));
    }
    Ok(std::mem::transmute_copy(&p))
}

impl SqliteApi {
    #[cfg(windows)]
    pub fn load() -> Result<Self, String> {
        unsafe {
            let name = CString::new("winsqlite3.dll").map_err(|e| e.to_string())?;
            let lib = LoadLibraryA(name.as_ptr());
            if lib.is_null() {
                return Err("winsqlite3.dll not found on system".to_string());
            }
            Ok(Self {
                open: load_sym(lib, "sqlite3_open")?,
                close: load_sym(lib, "sqlite3_close")?,
                exec: load_sym(lib, "sqlite3_exec")?,
                prepare_v2: load_sym(lib, "sqlite3_prepare_v2")?,
                step: load_sym(lib, "sqlite3_step")?,
                finalize: load_sym(lib, "sqlite3_finalize")?,
                column_count: load_sym(lib, "sqlite3_column_count")?,
                column_name: load_sym(lib, "sqlite3_column_name")?,
                column_text: load_sym(lib, "sqlite3_column_text")?,
                errmsg: load_sym(lib, "sqlite3_errmsg")?,
                free: load_sym(lib, "sqlite3_free")?,
            })
        }
    }

    #[cfg(not(windows))]
    pub fn load() -> Result<Self, String> {
        Err("winsqlite3.dll is Windows-only".to_string())
    }
}

pub struct SqliteDb {
    handle: *mut c_void,
}

impl SqliteDb {
    pub fn open(api: &SqliteApi, path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let cpath = CString::new(path.to_string_lossy().as_ref()).map_err(|e| e.to_string())?;
        let mut handle: *mut c_void = ptr::null_mut();
        let rc = unsafe { (api.open)(cpath.as_ptr(), &mut handle) };
        if rc != SQLITE_OK || handle.is_null() {
            return Err(format!("sqlite3_open failed (rc={rc})"));
        }
        Ok(Self { handle })
    }

    pub fn exec(&self, api: &SqliteApi, sql: &str) -> Result<(), String> {
        let csql = CString::new(sql).map_err(|e| e.to_string())?;
        let mut err_ptr: *mut c_char = ptr::null_mut();
        let rc = unsafe { (api.exec)(self.handle, csql.as_ptr(), None, ptr::null_mut(), &mut err_ptr) };
        if rc != SQLITE_OK {
            let msg = if !err_ptr.is_null() {
                let s = unsafe { CStr::from_ptr(err_ptr).to_string_lossy().into_owned() };
                unsafe { (api.free)(err_ptr as *mut c_void) };
                s
            } else {
                format!("sqlite3_exec failed (rc={rc})")
            };
            return Err(msg);
        }
        Ok(())
    }

    pub fn query(
        &self,
        api: &SqliteApi,
        sql: &str,
    ) -> Result<(Vec<String>, Vec<Vec<Option<String>>>), String> {
        let csql = CString::new(sql).map_err(|e| e.to_string())?;
        let mut stmt: *mut c_void = ptr::null_mut();
        let rc = unsafe { (api.prepare_v2)(self.handle, csql.as_ptr(), -1, &mut stmt, ptr::null_mut()) };
        if rc != SQLITE_OK || stmt.is_null() {
            let msg = unsafe {
                let p = (api.errmsg)(self.handle);
                if p.is_null() {
                    format!("sqlite3_prepare_v2 failed (rc={rc})")
                } else {
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            return Err(msg);
        }

        let col_count = unsafe { (api.column_count)(stmt) }.max(0) as usize;
        let mut cols = Vec::with_capacity(col_count);
        for i in 0..col_count {
            let name = unsafe {
                let p = (api.column_name)(stmt, i as c_int);
                if p.is_null() {
                    format!("col{i}")
                } else {
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            cols.push(name);
        }

        let mut rows = Vec::new();
        loop {
            let step_rc = unsafe { (api.step)(stmt) };
            if step_rc != SQLITE_ROW {
                break;
            }
            let mut row = Vec::with_capacity(col_count);
            for i in 0..col_count {
                let cell = unsafe {
                    let p = (api.column_text)(stmt, i as c_int);
                    if p.is_null() {
                        None
                    } else {
                        Some(CStr::from_ptr(p).to_string_lossy().into_owned())
                    }
                };
                row.push(cell);
            }
            rows.push(row);
        }

        unsafe {
            (api.finalize)(stmt);
        }
        Ok((cols, rows))
    }

    pub fn close(mut self, api: &SqliteApi) {
        if !self.handle.is_null() {
            unsafe {
                (api.close)(self.handle);
            }
            self.handle = ptr::null_mut();
        }
    }
}
