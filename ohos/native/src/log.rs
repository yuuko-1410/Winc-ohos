//! Small HiLog wrapper so host diagnostics are visible in `hilog` on device.

use std::ffi::CString;
use std::os::raw::c_char;

use crate::ffi::OH_LOG_PrintMsg;

const LOG_APP: i32 = 0;
const LOG_INFO: i32 = 4;
const LOG_WARN: i32 = 5;
const LOG_ERROR: i32 = 6;
const DOMAIN: u32 = 0xD002;

fn write(level: i32, message: &str) {
    let line = CString::new(message).unwrap_or_default();
    unsafe {
        OH_LOG_PrintMsg(
            LOG_APP,
            level,
            DOMAIN,
            c"CPUI".as_ptr() as *const c_char,
            line.as_ptr(),
        );
    }
    eprintln!("[cpui] {message}");
}

pub fn info(message: &str) {
    write(LOG_INFO, message);
}

pub fn warn(message: &str) {
    write(LOG_WARN, message);
}

pub fn error(message: &str) {
    write(LOG_ERROR, message);
}
