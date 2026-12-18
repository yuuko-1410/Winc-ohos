//! Raw OHOS NDK / Node-API declarations used by the host.
//!
//! The layouts mirror the HarmonyOS API 26 headers:
//! - `ace/xcomponent/native_interface_xcomponent.h`
//! - `native_window/external_window.h`, `native_window/buffer_handle.h`
//! - `napi/native_api.h`
//! - `hilog/log.h`

use std::ffi::c_void;
use std::os::raw::c_char;

pub type NapiEnv = *mut c_void;
pub type NapiValue = *mut c_void;
pub type NapiCallbackInfo = *mut c_void;
pub type NapiCallback = extern "C" fn(NapiEnv, NapiCallbackInfo) -> NapiValue;

#[repr(C)]
pub struct NapiModule {
    pub nm_version: i32,
    pub nm_flags: u32,
    pub nm_filename: *const c_char,
    pub nm_register_func: Option<NapiCallback>,
    pub nm_modname: *const c_char,
    pub nm_priv: *mut c_void,
    pub reserved: [*mut c_void; 4],
}

unsafe impl Sync for NapiModule {}

pub const SET_BUFFER_GEOMETRY: i32 = 0;
pub const SET_FORMAT: i32 = 3;
/// `OH_NativeBuffer_Format::NATIVEBUFFER_PIXEL_FMT_BGRA_8888`
pub const FORMAT_BGRA_8888: i32 = 20;
/// `OH_NativeBuffer_Format::NATIVEBUFFER_PIXEL_FMT_RGBA_8888`
pub const FORMAT_RGBA_8888: i32 = 12;
/// `OH_NativeBuffer_Format::NATIVEBUFFER_PIXEL_FMT_RGBX_8888`
pub const FORMAT_RGBX_8888: i32 = 11;
/// `OH_NativeBuffer_ColorSpace::OH_COLORSPACE_BT709_FULL`
pub const COLORSPACE_BT709_FULL: i32 = 3;

pub const MOUSE_PRESS: i32 = 1;
pub const MOUSE_RELEASE: i32 = 2;
pub const MOUSE_MOVE: i32 = 3;
pub const MOUSE_CANCEL: i32 = 4;

pub const SOURCE_TYPE_UNKNOWN: i32 = 0;
pub const SOURCE_TYPE_MOUSE: i32 = 1;
pub const SOURCE_TYPE_TOUCHPAD: i32 = 3;

pub const BUTTON_RIGHT: i32 = 0x02;
pub const BUTTON_MIDDLE: i32 = 0x04;

#[repr(C)]
pub struct BufferHandle {
    pub fd: i32,
    pub width: i32,
    pub stride: i32,
    pub height: i32,
    pub size: i32,
    pub format: i32,
    pub usage: u64,
    pub vir_addr: *mut c_void,
    pub key: i32,
    pub phy_addr: u64,
    pub reserve_fds: u32,
    pub reserve_ints: u32,
    // `reserve[0]` flexible array follows; never accessed by this host.
}

#[repr(C)]
pub struct Region {
    pub rects: *mut c_void,
    pub rect_number: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TouchPoint {
    pub id: i32,
    pub screen_x: f32,
    pub screen_y: f32,
    pub x: f32,
    pub y: f32,
    pub kind: i32,
    pub size: f64,
    pub force: f32,
    pub time_stamp: i64,
    pub is_pressed: bool,
}

#[repr(C)]
pub struct TouchEvent {
    pub id: i32,
    pub screen_x: f32,
    pub screen_y: f32,
    pub x: f32,
    pub y: f32,
    pub kind: i32,
    pub size: f64,
    pub force: f32,
    pub device_id: i64,
    pub time_stamp: i64,
    pub touch_points: [TouchPoint; 10],
    pub num_points: u32,
}

#[repr(C)]
pub struct MouseEvent {
    pub x: f32,
    pub y: f32,
    pub screen_x: f32,
    pub screen_y: f32,
    pub timestamp: i64,
    pub action: i32,
    pub button: i32,
}

pub type XComponentEventFn = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;

#[repr(C)]
pub struct XComponentCallback {
    pub on_surface_created: XComponentEventFn,
    pub on_surface_changed: XComponentEventFn,
    pub on_surface_destroyed: XComponentEventFn,
    pub dispatch_touch_event: XComponentEventFn,
}

#[repr(C)]
pub struct MouseEventCallback {
    pub dispatch_mouse_event: XComponentEventFn,
    pub dispatch_hover_event: Option<unsafe extern "C" fn(*mut c_void, bool)>,
}

pub type OnFrameFn = Option<unsafe extern "C" fn(*mut c_void, u64, u64)>;

unsafe extern "C" {
    // ---- Node-API: provided at runtime by libace_napi.z.so ----
    pub fn napi_module_register(module: *mut NapiModule);
    pub fn napi_get_cb_info(
        env: NapiEnv,
        info: NapiCallbackInfo,
        argc: *mut usize,
        argv: *mut NapiValue,
        this_arg: *mut NapiValue,
        data: *mut *mut c_void,
    ) -> i32;
    pub fn napi_get_value_double(env: NapiEnv, value: NapiValue, result: *mut f64) -> i32;
    pub fn napi_get_value_string_utf8(
        env: NapiEnv,
        value: NapiValue,
        buf: *mut c_char,
        bufsize: usize,
        result: *mut usize,
    ) -> i32;
    pub fn napi_create_string_utf8(
        env: NapiEnv,
        value: *const c_char,
        length: usize,
        result: *mut NapiValue,
    ) -> i32;
    pub fn napi_create_function(
        env: NapiEnv,
        name: *const c_char,
        length: usize,
        callback: Option<NapiCallback>,
        data: *mut c_void,
        result: *mut NapiValue,
    ) -> i32;
    pub fn napi_set_named_property(
        env: NapiEnv,
        object: NapiValue,
        name: *const c_char,
        value: NapiValue,
    ) -> i32;
    pub fn napi_get_named_property(
        env: NapiEnv,
        object: NapiValue,
        name: *const c_char,
        result: *mut NapiValue,
    ) -> i32;
    pub fn napi_get_undefined(env: NapiEnv, result: *mut NapiValue) -> i32;
    pub fn napi_unwrap(env: NapiEnv, object: NapiValue, result: *mut *mut c_void) -> i32;
    pub fn napi_call_function(
        env: NapiEnv,
        recv: NapiValue,
        func: NapiValue,
        argc: usize,
        argv: *const NapiValue,
        result: *mut NapiValue,
    ) -> i32;
    pub fn napi_create_threadsafe_function(
        env: NapiEnv,
        func: NapiValue,
        async_resource: NapiValue,
        async_resource_name: NapiValue,
        max_queue_size: usize,
        initial_thread_count: usize,
        thread_finalize_data: *mut c_void,
        thread_finalize_cb: Option<extern "C" fn(NapiEnv, *mut c_void, *mut c_void)>,
        context: *mut c_void,
        call_js_cb: Option<extern "C" fn(NapiEnv, NapiValue, *mut c_void, *mut c_void)>,
        result: *mut *mut c_void,
    ) -> i32;
    pub fn napi_call_threadsafe_function(func: *mut c_void, data: *mut c_void, mode: i32) -> i32;
    pub fn napi_release_threadsafe_function(func: *mut c_void, mode: i32) -> i32;

    // ---- XComponent: libace_ndk.z.so ----
    pub fn OH_NativeXComponent_GetXComponentSize(
        component: *mut c_void,
        window: *const c_void,
        width: *mut u64,
        height: *mut u64,
    ) -> i32;
    pub fn OH_NativeXComponent_RegisterCallback(
        component: *mut c_void,
        callback: *mut XComponentCallback,
    ) -> i32;
    pub fn OH_NativeXComponent_RegisterMouseEventCallback(
        component: *mut c_void,
        callback: *mut MouseEventCallback,
    ) -> i32;
    pub fn OH_NativeXComponent_RegisterKeyEventCallback(
        component: *mut c_void,
        callback: XComponentEventFn,
    ) -> i32;
    pub fn OH_NativeXComponent_RegisterOnFrameCallback(
        component: *mut c_void,
        callback: OnFrameFn,
    ) -> i32;
    pub fn OH_NativeXComponent_RegisterSurfaceShowCallback(
        component: *mut c_void,
        callback: XComponentEventFn,
    ) -> i32;
    pub fn OH_NativeXComponent_RegisterSurfaceHideCallback(
        component: *mut c_void,
        callback: XComponentEventFn,
    ) -> i32;
    pub fn OH_NativeXComponent_GetTouchEvent(
        component: *mut c_void,
        window: *const c_void,
        touch_event: *mut TouchEvent,
    ) -> i32;
    pub fn OH_NativeXComponent_GetTouchEventSourceType(
        component: *mut c_void,
        point_id: i32,
        source_type: *mut i32,
    ) -> i32;
    pub fn OH_NativeXComponent_GetMouseEvent(
        component: *mut c_void,
        window: *const c_void,
        mouse_event: *mut MouseEvent,
    ) -> i32;
    pub fn OH_NativeXComponent_GetKeyEvent(
        component: *mut c_void,
        key_event: *mut *mut c_void,
    ) -> i32;
    pub fn OH_NativeXComponent_GetKeyEventAction(key_event: *mut c_void, action: *mut i32) -> i32;
    pub fn OH_NativeXComponent_GetKeyEventCode(key_event: *mut c_void, code: *mut i32) -> i32;
    pub fn OH_NativeXComponent_GetKeyEventModifierKeyStates(
        key_event: *mut c_void,
        keys: *mut u64,
    ) -> i32;

    // ---- NativeWindow: libnative_window.so ----
    pub fn OH_NativeWindow_SetColorSpace(window: *mut c_void, color_space: i32) -> i32;
    pub fn OH_NativeWindow_NativeWindowHandleOpt(window: *mut c_void, code: i32, ...) -> i32;
    pub fn OH_NativeWindow_NativeWindowRequestBuffer(
        window: *mut c_void,
        buffer: *mut *mut c_void,
        fence_fd: *mut i32,
    ) -> i32;
    pub fn OH_NativeWindow_GetBufferHandleFromNative(buffer: *mut c_void) -> *mut BufferHandle;
    pub fn OH_NativeWindow_NativeWindowFlushBuffer(
        window: *mut c_void,
        buffer: *mut c_void,
        fence_fd: i32,
        region: Region,
    ) -> i32;
    pub fn OH_NativeWindow_NativeWindowAbortBuffer(window: *mut c_void, buffer: *mut c_void)
    -> i32;

    // ---- File URI: libohfileuri.so ----
    pub fn OH_FileUri_GetUriFromPath(
        path: *const c_char,
        length: u32,
        result: *mut *mut c_char,
    ) -> i32;
    pub fn OH_FileUri_GetPathFromUri(
        uri: *const c_char,
        length: u32,
        result: *mut *mut c_char,
    ) -> i32;

    // ---- HiLog: libhilog_ndk.z.so ----
    pub fn OH_LOG_PrintMsg(
        log_type: i32,
        level: i32,
        domain: u32,
        tag: *const c_char,
        message: *const c_char,
    ) -> i32;
}

#[repr(C)]
pub struct NativeChildProcessFd {
    pub fd_name: *mut c_char,
    pub fd: i32,
    pub next: *mut NativeChildProcessFd,
}

#[repr(C)]
pub struct NativeChildProcessFdList {
    pub head: *mut NativeChildProcessFd,
}

#[repr(C)]
pub struct NativeChildProcessArgs {
    pub entry_params: *mut c_char,
    pub fd_list: NativeChildProcessFdList,
}
