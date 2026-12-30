//! Minimal zero-crate SQLite FFI wrapper backed by the official amalgamation
//! compiled into the binary as a native object.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};

const SQLITE_OK: c_int = 0;

#[repr(C)]
pub(crate) struct Sqlite3 {
    _opaque: [u8; 0],
}

extern "C" {
    fn sqlite3_open(filename: *const c_char, pp_db: *mut *mut Sqlite3) -> c_int;
    fn sqlite3_close(db: *mut Sqlite3) -> c_int;
    fn sqlite3_exec(
        db: *mut Sqlite3,
        sql: *const c_char,
        callback: Option<extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int>,
        arg: *mut c_void,
        errmsg: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_free(ptr: *mut c_void);
    fn sqlite3_busy_timeout(db: *mut Sqlite3, ms: c_int) -> c_int;
    fn sqlite3_errmsg(db: *mut Sqlite3) -> *const c_char;
}

pub(crate) fn sql_str(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub(crate) fn sql_i64(n: i64) -> String {
    n.to_string()
}

extern "C" fn collect_rows(
    arg: *mut c_void,
    ncols: c_int,
    values: *mut *mut c_char,
    _columns: *mut *mut c_char,
) -> c_int {
    let rows = unsafe { &mut *(arg as *mut Vec<Vec<String>>) };
    let mut row = Vec::with_capacity(ncols.max(0) as usize);
    for i in 0..ncols as isize {
        let p = unsafe { *values.offset(i) };
        row.push(if p.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(p).to_string_lossy().into_owned() }
        });
    }
    rows.push(row);
    0
}

pub(crate) struct Db {
    handle: *mut Sqlite3,
}

unsafe impl Send for Db {}

impl Db {
    pub(crate) fn open(path: &str) -> Result<Db, String> {
        let cpath = CString::new(path).map_err(|_| "数据库路径含非法字符".to_string())?;
        let mut handle: *mut Sqlite3 = std::ptr::null_mut();
        let rc = unsafe { sqlite3_open(cpath.as_ptr(), &mut handle) };
        if rc != SQLITE_OK || handle.is_null() {
            let msg = if handle.is_null() {
                format!("sqlite3_open 失败: {}", rc)
            } else {
                let s = unsafe {
                    let p = sqlite3_errmsg(handle);
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                };
                unsafe { sqlite3_close(handle) };
                s
            };
            return Err(msg);
        }
        unsafe { sqlite3_busy_timeout(handle, 10000) };
        Ok(Db { handle })
    }

    pub(crate) fn exec(&self, sql: &str) -> Result<(), String> {
        let csql = CString::new(sql).map_err(|_| "SQL 含 NUL 字符".to_string())?;
        let mut errmsg: *mut c_char = std::ptr::null_mut();
        let rc = unsafe { sqlite3_exec(self.handle, csql.as_ptr(), None, std::ptr::null_mut(), &mut errmsg) };
        if rc != SQLITE_OK {
            return Err(take_errmsg(rc, errmsg));
        }
        Ok(())
    }

    pub(crate) fn query(&self, sql: &str) -> Result<Vec<Vec<String>>, String> {
        let csql = CString::new(sql).map_err(|_| "SQL 含 NUL 字符".to_string())?;
        let mut rows: Vec<Vec<String>> = Vec::new();
        let arg = &mut rows as *mut Vec<Vec<String>> as *mut c_void;
        let mut errmsg: *mut c_char = std::ptr::null_mut();
        let rc = unsafe { sqlite3_exec(self.handle, csql.as_ptr(), Some(collect_rows), arg, &mut errmsg) };
        if rc != SQLITE_OK {
            return Err(take_errmsg(rc, errmsg));
        }
        Ok(rows)
    }

    pub(crate) fn query_one(&self, sql: &str) -> Result<Option<Vec<String>>, String> {
        Ok(self.query(sql)?.into_iter().next())
    }
}

fn take_errmsg(rc: c_int, errmsg: *mut c_char) -> String {
    if errmsg.is_null() {
        format!("SQLite 错误 {}", rc)
    } else {
        let s = unsafe { CStr::from_ptr(errmsg).to_string_lossy().into_owned() };
        unsafe { sqlite3_free(errmsg as *mut c_void) };
        s
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { sqlite3_close(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}
