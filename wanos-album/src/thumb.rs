//! Thumbnail generation FFI backed by stb_image (compiled from native/wa_native.c).

use std::ffi::CString;
use std::os::raw::{c_char, c_int};

extern "C" {
    fn wa_make_thumbnail(src: *const c_char, dst: *const c_char, max_side: c_int, quality: c_int) -> c_int;
    fn wa_image_size(src: *const c_char, w: *mut c_int, h: *mut c_int) -> c_int;
}

/// Generate a JPEG thumbnail whose longest side is <= max_side.
/// Returns true on success.
pub(crate) fn make_thumbnail(src: &str, dst: &str, max_side: i32, quality: i32) -> bool {
    let (Ok(a), Ok(b)) = (CString::new(src), CString::new(dst)) else {
        return false;
    };
    let rc = unsafe { wa_make_thumbnail(a.as_ptr(), b.as_ptr(), max_side, quality) };
    rc == 0
}

pub(crate) fn image_size(src: &str) -> Option<(i32, i32)> {
    let a = CString::new(src).ok()?;
    let mut w: c_int = 0;
    let mut h: c_int = 0;
    let rc = unsafe { wa_image_size(a.as_ptr(), &mut w, &mut h) };
    if rc == 0 && w > 0 && h > 0 {
        Some((w, h))
    } else {
        None
    }
}
