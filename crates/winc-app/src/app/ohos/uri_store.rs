//! Persistent URI permissions for files and folders picked through the OHOS document picker.

#![allow(unsafe_code)]

use std::ffi::{CString, c_char, c_void};
use std::path::Path;

const READ_MODE: u32 = 1;
const WRITE_MODE: u32 = 2;

#[repr(C)]
struct PolicyInfo {
    uri: *mut c_char,
    length: u32,
    operation_mode: u32,
}

#[repr(C)]
struct PolicyErrorResult {
    uri: *mut c_char,
    code: i32,
    #[allow(dead_code)]
    message: *mut c_char,
}

unsafe extern "C" {
    fn OH_FileShare_PersistPermission(
        policies: *const PolicyInfo,
        policy_num: u32,
        result: *mut *mut PolicyErrorResult,
        result_num: *mut u32,
    ) -> i32;
    fn OH_FileShare_ActivatePermission(
        policies: *const PolicyInfo,
        policy_num: u32,
        result: *mut *mut PolicyErrorResult,
        result_num: *mut u32,
    ) -> i32;
    fn OH_FileShare_ReleasePolicyErrorResult(result: *mut PolicyErrorResult, result_num: u32);
}

fn call_permission(activate: bool, uri: &str, mode: u32) -> bool {
    let Ok(uri) = CString::new(uri) else {
        return false;
    };
    let policy = PolicyInfo {
        uri: uri.as_ptr() as *mut c_char,
        length: uri.as_bytes().len() as u32,
        operation_mode: mode,
    };
    let mut result: *mut PolicyErrorResult = std::ptr::null_mut();
    let mut result_num = 0u32;
    let status = unsafe {
        if activate {
            OH_FileShare_ActivatePermission(&policy, 1, &mut result, &mut result_num)
        } else {
            OH_FileShare_PersistPermission(&policy, 1, &mut result, &mut result_num)
        }
    };
    if !result.is_null() {
        unsafe { OH_FileShare_ReleasePolicyErrorResult(result, result_num) };
    }
    status == 0
}

fn parse_store(path: &Path) -> Vec<(u32, String)> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let (mode, uri) = line.split_once('\t')?;
            let mode: u32 = mode.parse().ok()?;
            (!uri.is_empty()).then(|| (mode, uri.to_owned()))
        })
        .collect()
}

fn write_store(path: &Path, entries: &[(u32, String)]) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut text = String::new();
    for (mode, uri) in entries {
        text.push_str(&format!("{mode}\t{uri}\n"));
    }
    let _ = std::fs::write(path, text);
}

pub(super) fn persist_uri(store: &Path, uri: &str) {
    if !uri.starts_with("file://") {
        return;
    }
    let mode = if call_permission(false, uri, READ_MODE | WRITE_MODE) {
        READ_MODE | WRITE_MODE
    } else if call_permission(false, uri, READ_MODE) {
        READ_MODE
    } else {
        return;
    };
    let mut entries = parse_store(store);
    if let Some((existing, _)) = entries.iter_mut().find(|(_, item)| item == uri) {
        *existing = (*existing).max(mode);
    } else {
        entries.push((mode, uri.to_owned()));
    }
    write_store(store, &entries);
}

pub(super) fn activate_all(store: &Path) {
    for (mode, uri) in parse_store(store) {
        let mode = if mode == 0 { READ_MODE } else { mode };
        if !call_permission(true, &uri, mode) && mode != READ_MODE {
            let _ = call_permission(true, &uri, READ_MODE);
        }
    }
}
