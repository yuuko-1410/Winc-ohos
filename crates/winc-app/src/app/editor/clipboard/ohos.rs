//! HarmonyOS system clipboard bridge through libpasteboard / libudmf.

#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

unsafe extern "C" {
    fn OH_Pasteboard_Create() -> *mut c_void;
    fn OH_Pasteboard_Destroy(pasteboard: *mut c_void);
    fn OH_Pasteboard_SetData(pasteboard: *mut c_void, data: *mut c_void) -> i32;
    fn OH_Pasteboard_GetData(pasteboard: *mut c_void, status: *mut i32) -> *mut c_void;
    fn OH_Pasteboard_HasType(pasteboard: *mut c_void, type_name: *const c_char) -> bool;

    fn OH_UdmfData_Create() -> *mut c_void;
    fn OH_UdmfData_Destroy(data: *mut c_void);
    fn OH_UdmfData_AddRecord(data: *mut c_void, record: *mut c_void) -> i32;
    fn OH_UdmfData_GetRecordCount(data: *mut c_void) -> i32;
    fn OH_UdmfData_GetRecord(data: *mut c_void, index: u32) -> *mut c_void;
    fn OH_UdmfData_GetPrimaryPlainText(data: *mut c_void, plain: *mut c_void) -> i32;
    fn OH_UdmfData_GetPrimaryHtml(data: *mut c_void, html: *mut c_void) -> i32;

    fn OH_UdmfRecord_Create() -> *mut c_void;
    fn OH_UdmfRecord_Destroy(record: *mut c_void);
    fn OH_UdmfRecord_AddPlainText(record: *mut c_void, plain: *mut c_void) -> i32;
    fn OH_UdmfRecord_GetFileUri(record: *mut c_void, file_uri: *mut c_void) -> i32;
    fn OH_UdmfRecord_AddFileUri(record: *mut c_void, file_uri: *mut c_void) -> i32;

    fn OH_UdsPlainText_Create() -> *mut c_void;
    fn OH_UdsPlainText_Destroy(plain: *mut c_void);
    fn OH_UdsPlainText_GetContent(plain: *mut c_void) -> *const c_char;
    fn OH_UdsPlainText_SetContent(plain: *mut c_void, content: *const c_char) -> i32;

    fn OH_UdsHtml_Create() -> *mut c_void;
    fn OH_UdsHtml_Destroy(html: *mut c_void);
    fn OH_UdsHtml_GetContent(html: *mut c_void) -> *const c_char;

    fn OH_UdsFileUri_Create() -> *mut c_void;
    fn OH_UdsFileUri_Destroy(file_uri: *mut c_void);
    fn OH_UdsFileUri_GetFileUri(file_uri: *mut c_void) -> *const c_char;
    fn OH_UdsFileUri_SetFileUri(file_uri: *mut c_void, uri: *const c_char) -> i32;
    fn OH_UdsFileUri_SetFileType(file_uri: *mut c_void, file_type: *const c_char) -> i32;

    fn OH_FileUri_GetUriFromPath(path: *const c_char, length: u32, result: *mut *mut c_char)
        -> i32;
    fn OH_FileUri_GetPathFromUri(uri: *const c_char, length: u32, result: *mut *mut c_char) -> i32;
}

struct Pasteboard(*mut c_void);

impl Pasteboard {
    fn create() -> Option<Self> {
        let ptr = unsafe { OH_Pasteboard_Create() };
        (!ptr.is_null()).then_some(Self(ptr))
    }

    fn ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for Pasteboard {
    fn drop(&mut self) {
        unsafe { OH_Pasteboard_Destroy(self.0) };
    }
}

struct UdmfData(*mut c_void);

impl UdmfData {
    fn create() -> Option<Self> {
        let ptr = unsafe { OH_UdmfData_Create() };
        (!ptr.is_null()).then_some(Self(ptr))
    }

    fn ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for UdmfData {
    fn drop(&mut self) {
        unsafe { OH_UdmfData_Destroy(self.0) };
    }
}

struct Record(*mut c_void);

impl Record {
    fn create() -> Option<Self> {
        let ptr = unsafe { OH_UdmfRecord_Create() };
        (!ptr.is_null()).then_some(Self(ptr))
    }

    fn ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for Record {
    fn drop(&mut self) {
        unsafe { OH_UdmfRecord_Destroy(self.0) };
    }
}

struct PlainText(*mut c_void);

impl PlainText {
    fn create() -> Option<Self> {
        let ptr = unsafe { OH_UdsPlainText_Create() };
        (!ptr.is_null()).then_some(Self(ptr))
    }

    fn ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for PlainText {
    fn drop(&mut self) {
        unsafe { OH_UdsPlainText_Destroy(self.0) };
    }
}

struct Html(*mut c_void);

impl Html {
    fn create() -> Option<Self> {
        let ptr = unsafe { OH_UdsHtml_Create() };
        (!ptr.is_null()).then_some(Self(ptr))
    }

    fn ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for Html {
    fn drop(&mut self) {
        unsafe { OH_UdsHtml_Destroy(self.0) };
    }
}

struct FileUri(*mut c_void);

impl FileUri {
    fn create() -> Option<Self> {
        let ptr = unsafe { OH_UdsFileUri_Create() };
        (!ptr.is_null()).then_some(Self(ptr))
    }

    fn ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for FileUri {
    fn drop(&mut self) {
        unsafe { OH_UdsFileUri_Destroy(self.0) };
    }
}

fn has_type(pasteboard: &Pasteboard, type_name: &CStr) -> bool {
    unsafe { OH_Pasteboard_HasType(pasteboard.ptr(), type_name.as_ptr()) }
}

fn get_data(pasteboard: &Pasteboard) -> Option<UdmfData> {
    let mut status = -1;
    let ptr = unsafe { OH_Pasteboard_GetData(pasteboard.ptr(), &mut status) };
    (status == 0 && !ptr.is_null()).then_some(UdmfData(ptr))
}

fn c_string(text: &str) -> Option<CString> {
    CString::new(text).ok()
}

fn c_ptr_to_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    Some(
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned(),
    )
}

fn owned_c_string(ptr: *mut c_char) -> Option<String> {
    let text = c_ptr_to_string(ptr);
    unsafe { libc::free(ptr as *mut c_void) };
    text
}

pub(super) fn set_text(text: &str) -> bool {
    let Some(text) = c_string(text) else {
        return false;
    };
    let Some(pasteboard) = Pasteboard::create() else {
        return false;
    };
    let Some(plain) = PlainText::create() else {
        return false;
    };
    if unsafe { OH_UdsPlainText_SetContent(plain.ptr(), text.as_ptr()) } != 0 {
        return false;
    }
    let Some(record) = Record::create() else {
        return false;
    };
    if unsafe { OH_UdmfRecord_AddPlainText(record.ptr(), plain.ptr()) } != 0 {
        return false;
    }
    let Some(data) = UdmfData::create() else {
        return false;
    };
    if unsafe { OH_UdmfData_AddRecord(data.ptr(), record.ptr()) } != 0 {
        return false;
    }
    unsafe { OH_Pasteboard_SetData(pasteboard.ptr(), data.ptr()) == 0 }
}

pub(super) fn text() -> Option<String> {
    text_with_status().0
}

/// 读取剪贴板文本，并返回是否因为缺少 READ_PASTEBOARD 权限而被拒绝。
pub(super) fn text_with_status() -> (Option<String>, bool) {
    let Some(pasteboard) = Pasteboard::create() else {
        return (None, true);
    };
    let mut status = -1;
    let ptr = unsafe { OH_Pasteboard_GetData(pasteboard.ptr(), &mut status) };
    if status != 0 || ptr.is_null() {
        return (None, true);
    }
    let data = UdmfData(ptr);
    let Some(plain) = PlainText::create() else {
        return (None, true);
    };
    let ok = unsafe { OH_UdmfData_GetPrimaryPlainText(data.ptr(), plain.ptr()) } == 0;
    let text = ok
        .then(|| c_ptr_to_string(unsafe { OH_UdsPlainText_GetContent(plain.ptr()) }))
        .flatten();
    if text.is_none() {
        return (None, true);
    }
    (text, false)
}

pub(super) fn html() -> Option<String> {
    let pasteboard = Pasteboard::create()?;
    if !has_type(&pasteboard, c"text/html") {
        return None;
    }
    let data = get_data(&pasteboard)?;
    let html = Html::create()?;
    let ok = unsafe { OH_UdmfData_GetPrimaryHtml(data.ptr(), html.ptr()) } == 0;
    ok.then(|| c_ptr_to_string(unsafe { OH_UdsHtml_GetContent(html.ptr()) }))
        .flatten()
}

fn path_from_uri(uri: &str) -> Option<PathBuf> {
    let uri = c_string(uri)?;
    let mut out: *mut c_char = null_mut();
    let status =
        unsafe { OH_FileUri_GetPathFromUri(uri.as_ptr(), uri.as_bytes().len() as u32, &mut out) };
    if status != 0 {
        return None;
    }
    owned_c_string(out).map(PathBuf::from)
}

fn uri_from_path(path: &Path) -> Option<CString> {
    let absolute = std::path::absolute(path).ok()?;
    let text = c_string(absolute.to_string_lossy().as_ref())?;
    let mut out: *mut c_char = null_mut();
    let status =
        unsafe { OH_FileUri_GetUriFromPath(text.as_ptr(), text.as_bytes().len() as u32, &mut out) };
    if status != 0 {
        return None;
    }
    let uri = owned_c_string(out)?;
    c_string(&uri)
}

pub(super) fn files() -> Vec<PathBuf> {
    let Some(pasteboard) = Pasteboard::create() else {
        return Vec::new();
    };
    if !(has_type(&pasteboard, c"text/uri")
        || has_type(&pasteboard, c"general.file-uri")
        || has_type(&pasteboard, c"general.file"))
    {
        return Vec::new();
    }
    let Some(data) = get_data(&pasteboard) else {
        return Vec::new();
    };
    let count = unsafe { OH_UdmfData_GetRecordCount(data.ptr()) }.max(0) as u32;
    let mut paths = Vec::new();
    for index in 0..count {
        let record = unsafe { OH_UdmfData_GetRecord(data.ptr(), index) };
        if record.is_null() {
            continue;
        }
        let Some(file_uri) = FileUri::create() else {
            continue;
        };
        if unsafe { OH_UdmfRecord_GetFileUri(record, file_uri.ptr()) } != 0 {
            continue;
        }
        let Some(uri) = c_ptr_to_string(unsafe { OH_UdsFileUri_GetFileUri(file_uri.ptr()) }) else {
            continue;
        };
        if let Some(path) = path_from_uri(&uri) {
            paths.push(path);
        }
    }
    paths
}

pub(super) fn set_files(paths: &[PathBuf]) -> bool {
    let uris: Vec<CString> = paths
        .iter()
        .filter(|path| !winc_backend::is_remote(path) && path.symlink_metadata().is_ok())
        .filter_map(|path| uri_from_path(path))
        .collect();
    if uris.is_empty() {
        return false;
    }
    let Some(pasteboard) = Pasteboard::create() else {
        return false;
    };
    let Some(data) = UdmfData::create() else {
        return false;
    };
    for uri in &uris {
        let Some(file_uri) = FileUri::create() else {
            return false;
        };
        if unsafe { OH_UdsFileUri_SetFileUri(file_uri.ptr(), uri.as_ptr()) } != 0 {
            return false;
        }
        // `general.file` is the UTD type for generic files and directories.
        if unsafe { OH_UdsFileUri_SetFileType(file_uri.ptr(), c"general.file".as_ptr()) } != 0 {
            return false;
        }
        let Some(record) = Record::create() else {
            return false;
        };
        if unsafe { OH_UdmfRecord_AddFileUri(record.ptr(), file_uri.ptr()) } != 0 {
            return false;
        }
        if unsafe { OH_UdmfData_AddRecord(data.ptr(), record.ptr()) } != 0 {
            return false;
        }
    }
    unsafe { OH_Pasteboard_SetData(pasteboard.ptr(), data.ptr()) == 0 }
}
