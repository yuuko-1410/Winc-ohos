//! HarmonyOS host: NAPI lifecycle, XComponent callbacks and NativeWindow presentation.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};

use winc_app::OhosHost;

use crate::ffi::*;
use crate::log;

thread_local! {
    // XComponent callbacks, NAPI calls and Winc's editor UI all live on the ArkUI/JS thread.
    // Winc's App is not Send, so the host is confined to that thread.
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    static DESIRED_DENSITY: Cell<f32> = const { Cell::new(0.0) };
    static PICK_TSFN: Cell<usize> = const { Cell::new(0) };
    static IME_TSFN: Cell<usize> = const { Cell::new(0) };
    static SYSTEM_TSFN: Cell<usize> = const { Cell::new(0) };
}

static WAKE_TSFN: AtomicUsize = AtomicUsize::new(0);
static CLIPBOARD_TSFN: AtomicUsize = AtomicUsize::new(0);

struct Host {
    winc: OhosHost,
    mouse_button: i32,
    mouse_x: f32,
    mouse_y: f32,
    window: usize,
    surface_w: u32,
    surface_h: u32,
    density: f32,
    configured: Option<(u32, u32)>,
    present_failures: u32,
    last_ime: String,
}

impl Host {
    fn new(files_dir: &str, density: f32) -> Option<Self> {
        let winc = OhosHost::new(files_dir)?;
        Some(Self {
            winc,
            mouse_button: 0,
            mouse_x: 0.0,
            mouse_y: 0.0,
            window: 0,
            surface_w: 0,
            surface_h: 0,
            density: if density > 0.0 { density } else { 1.0 },
            configured: None,
            present_failures: 0,
            last_ime: String::new(),
        })
    }

    fn set_surface(&mut self, window: usize, width: u32, height: u32, density: f32) {
        if window != 0 {
            self.window = window;
        }
        if width == 0 || height == 0 {
            return;
        }
        self.surface_w = width;
        self.surface_h = height;
        if density > 0.0 {
            self.density = density;
        }
        let density = if self.density > 0.01 {
            self.density
        } else {
            1.0
        };
        self.winc.set_size(width, height, density);
        self.configured = None;
    }

    fn poll_picks(&mut self) {
        while let Some(request) = self.winc.take_pick_request() {
            let name = request.name.replace(['|', '\n', '\r'], "_");
            let filters = request.filters.replace(['|', '\n', '\r'], "");
            let payload = format!("{}|{}|{}|{}", request.id, request.mode, name, filters);
            send_to_js(PICK_TSFN.with(Cell::get), payload);
        }
    }

    fn poll_system(&mut self) {
        while let Some(action) = self.winc.take_system_action() {
            let payload = match action {
                winc_app::OhosSystemAction::OpenUrl(url) => format!("open_url\n{url}"),
                winc_app::OhosSystemAction::OpenPath(path) => {
                    let uri = path_to_uri(&path).unwrap_or_else(|| path.to_string_lossy().into_owned());
                    format!("open_path\n{uri}")
                }
                winc_app::OhosSystemAction::Reveal(path) => {
                    let folder = if path.is_dir() {
                        path.as_path()
                    } else {
                        path.parent().unwrap_or(path.as_path())
                    };
                    let uri = path_to_uri(folder)
                        .unwrap_or_else(|| folder.to_string_lossy().into_owned());
                    format!("reveal\n{uri}")
                }
                winc_app::OhosSystemAction::Trash(path) => {
                    let uri = path_to_uri(&path).unwrap_or_else(|| path.to_string_lossy().into_owned());
                    format!("trash\n{uri}")
                }
            };
            send_to_js(SYSTEM_TSFN.with(Cell::get), payload);
        }
    }

    fn tick_and_present(&mut self) {
        self.winc.poll_events();
        self.poll_picks();
        self.poll_system();
        self.winc.poll_terminal();
        if self.window != 0 && self.winc.render_if_needed() {
            let window = self.window as *mut c_void;
            let mut configured = self.configured;
            let result = match self.winc.snapshot() {
                Some(snapshot) => present(window, snapshot, &mut configured),
                None => Ok(()),
            };
            match result {
                Ok(()) => self.present_failures = 0,
                Err(error) => {
                    self.present_failures += 1;
                    if self.present_failures <= 6 {
                        log::error(&format!("present failed: {error}"));
                    }
                }
            }
            self.configured = configured;
        }
        self.sync_ime();
    }

    fn sync_ime(&mut self) {
        let state = self.winc.ime_state();
        let payload = format!(
            "{}|{:.0}|{:.0}|{:.0}|{:.0}",
            u8::from(state.active),
            state.x,
            state.y,
            state.w,
            state.h
        );
        if payload != self.last_ime && send_to_js(IME_TSFN.with(Cell::get), payload.clone()) {
            self.last_ime = payload;
        }
    }
}

fn with_host<R>(f: impl FnOnce(&mut Host) -> R) -> Option<R> {
    HOST.with(|cell| cell.borrow_mut().as_mut().map(f))
}

/// Map Winc's XDG/HOME directories into the HarmonyOS application sandbox.
fn configure_data_dirs(files_dir: &str) {
    if files_dir.is_empty() {
        return;
    }
    let root = std::path::Path::new(files_dir);
    let config = root.join("config");
    let state = root.join("state");
    let cache = root.join("cache");
    let data = root.join("data");
    let home = root.join("home");
    for dir in [&config, &state, &cache, &data, &home] {
        let _ = std::fs::create_dir_all(dir);
    }
    // SAFETY: called once on the UI thread before Winc starts any background threads.
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", &config);
        std::env::set_var("XDG_STATE_HOME", &state);
        std::env::set_var("XDG_CACHE_HOME", &cache);
        std::env::set_var("XDG_DATA_HOME", &data);
        std::env::set_var("HOME", &home);
        let user_bin = "/system/usr/bin:/system/bin:/storage/Users/currentUser/.harmonybrew/bin:/storage/Users/currentUser/.harmonybrew/sbin:/storage/Users/currentUser/.local/bin:/storage/Users/currentUser/usr/local/bin:/data/app/bin:/data/service/hnp/bin:/usr/bin:/bin";
        match std::env::var("PATH") {
            Ok(old) if !old.is_empty() => {
                let mut parts: Vec<&str> = user_bin.split(':').collect();
                parts.extend(old.split(':'));
                let mut seen = std::collections::HashSet::new();
                let path: Vec<&str> = parts
                    .into_iter()
                    .filter(|part| !part.is_empty() && seen.insert(*part))
                    .collect();
                std::env::set_var("PATH", path.join(":"));
            }
            _ => std::env::set_var("PATH", user_bin),
        }
        if std::path::Path::new("/system/usr/bin/zsh").is_file() {
            std::env::set_var("SHELL", "/system/usr/bin/zsh");
            let libs = "/system/usr/lib:/system/lib:/lib";
            match std::env::var("LD_LIBRARY_PATH") {
                Ok(old) if !old.is_empty() => std::env::set_var(
                    "LD_LIBRARY_PATH",
                    format!("{old}:{libs}"),
                ),
                _ => std::env::set_var("LD_LIBRARY_PATH", libs),
            }
        }
    }
}

pub fn start(files_dir: &str, density: f64) {
    let density = if density.is_finite() && density > 0.0 {
        density as f32
    } else {
        1.0
    };
    DESIRED_DENSITY.with(|d| d.set(density));
    HOST.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_some() {
            if let Some(host) = slot.as_mut() {
                host.density = density;
            }
            return;
        }
        configure_data_dirs(files_dir);
        winc_app::set_ohos_files_dir(files_dir);
        winc_app::set_ohos_clipboard_hook(Box::new(|| {
            let tsfn = CLIPBOARD_TSFN.load(Ordering::Acquire);
            if tsfn != 0 {
                send_to_js(tsfn, "paste".to_owned());
            }
        }));
        winc_app::set_ohos_wake(Box::new(wake_host));
        match Host::new(files_dir, density) {
            Some(host) => {
                log::info(&format!("started Winc host (density={density:.2})"));
                *slot = Some(host);
            }
            None => log::error("failed to initialize Winc host (fonts or app state)"),
        }
    });
}

pub fn set_density(density: f64) {
    if !density.is_finite() || density <= 0.0 {
        return;
    }
    let density = density as f32;
    DESIRED_DENSITY.with(|d| d.set(density));
    with_host(|host| {
        if (host.density - density).abs() > 0.001 {
            host.density = density;
            if host.surface_w > 0 && host.surface_h > 0 {
                host.winc.set_size(host.surface_w, host.surface_h, density);
                host.configured = None;
                host.tick_and_present();
            }
        }
    });
}

pub fn resize(width_vp: f64, height_vp: f64, density: f64) {
    if !width_vp.is_finite() || !height_vp.is_finite() || width_vp <= 0.0 || height_vp <= 0.0 {
        return;
    }
    let density = if density.is_finite() && density > 0.0 {
        density as f32
    } else {
        DESIRED_DENSITY.with(|d| {
            let d = d.get();
            if d > 0.0 { d } else { 1.0 }
        })
    };
    let width = (width_vp as f32 * density).round() as u32;
    let height = (height_vp as f32 * density).round() as u32;
    with_host(|host| {
        host.set_surface(host.window, width, height, density);
        host.tick_and_present();
    });
}

pub fn save_session() {
    with_host(|host| {
        host.winc.save_on_background();
    });
}

pub fn axis(dx: f32, dy: f32, x: f32, y: f32, phase: i32, mouse_wheel: bool) {
    with_host(|host| {
        host.winc.axis_scroll(dx, dy, x, y, phase, mouse_wheel);
        // Let the XComponent onFrame callback present on the next display refresh; rendering
        // synchronously for every axis event causes duplicate/unaligned frames and jank.
    });
}

fn ensure_host() -> bool {
    let density = DESIRED_DENSITY.with(|d| {
        let d = d.get();
        if d > 0.0 { d } else { 1.0 }
    });
    HOST.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Host::new("", density);
        }
        slot.is_some()
    })
}

extern "C" fn picker_call_js(
    env: NapiEnv,
    js_cb: NapiValue,
    _context: *mut c_void,
    data: *mut c_void,
) {
    if env.is_null() || js_cb.is_null() || data.is_null() {
        return;
    }
    let text = unsafe { CString::from_raw(data as *mut c_char) };
    unsafe {
        let mut arg = null_mut();
        let mut undefined = null_mut();
        if napi_create_string_utf8(env, text.as_ptr(), text.as_bytes().len(), &mut arg) == 0
            && napi_get_undefined(env, &mut undefined) == 0
        {
            let _ = napi_call_function(env, undefined, js_cb, 1, &arg, null_mut());
        }
    }
}

fn send_to_js(tsfn: usize, payload: String) -> bool {
    if tsfn == 0 {
        return false;
    }
    let text = match CString::new(payload) {
        Ok(text) => text,
        Err(_) => return false,
    };
    let raw = text.into_raw();
    let status = unsafe {
        napi_call_threadsafe_function(
            tsfn as *mut c_void,
            raw as *mut c_void,
            1, // napi_tsfn_nonblocking
        )
    };
    if status != 0 {
        unsafe {
            drop(CString::from_raw(raw));
        }
        log::warn("napi_call_threadsafe_function failed");
        false
    } else {
        true
    }
}

fn make_tsfn(env: NapiEnv, callback: NapiValue, name: &str) -> usize {
    let name = CString::new(name).unwrap_or_default();
    let mut resource_name = null_mut();
    unsafe {
        let _ = napi_create_string_utf8(
            env,
            name.as_ptr(),
            name.as_bytes().len(),
            &mut resource_name,
        );
    }
    let mut tsfn = null_mut();
    let status = unsafe {
        napi_create_threadsafe_function(
            env,
            callback,
            null_mut(),
            resource_name,
            0,
            1,
            null_mut(),
            None,
            null_mut(),
            Some(picker_call_js),
            &mut tsfn,
        )
    };
    if status == 0 {
        tsfn as usize
    } else {
        log::error(&format!("napi_create_threadsafe_function failed: {status}"));
        0
    }
}

fn replace_tsfn(
    slot: &'static std::thread::LocalKey<Cell<usize>>,
    env: NapiEnv,
    callback: NapiValue,
    name: &str,
) {
    let old = slot.with(Cell::get);
    if old != 0 {
        unsafe {
            napi_release_threadsafe_function(old as *mut c_void, 2 /* napi_tsfn_release */);
        }
        slot.with(|cell| cell.set(0));
    }
    let tsfn = make_tsfn(env, callback, name);
    if tsfn != 0 {
        slot.with(|cell| cell.set(tsfn));
        log::info(&format!("{name} listener installed"));
    }
}

pub fn set_ime_composing(composing: bool) {
    log::info(&format!("ime-composing {composing}"));
    with_host(|host| host.winc.set_ime_composing(composing));
}

pub fn ime_preedit(text: &str) {
    log::info(&format!("ime-preedit {text:?}"));
    with_host(|host| {
        host.winc.ime_preedit(text.to_owned());
        host.tick_and_present();
    });
}

pub fn ime_commit(text: &str) {
    log::info(&format!("ime-commit {text:?}"));
    with_host(|host| {
        host.winc.ime_commit(text.to_owned());
        host.tick_and_present();
    });
}

pub fn key_event(code: i32, action: i32, modifiers: u64) {
    with_host(|host| {
        log::info(&format!(
            "napi-key before code={code} action={action} mods={modifiers} {}",
            host.winc.debug_ime()
        ));
        host.winc.key_event(code, action, modifiers);
        log::info(&format!("napi-key after {}", host.winc.debug_ime()));
        host.tick_and_present();
    });
}

pub fn set_picker_listener(env: NapiEnv, callback: NapiValue) {
    replace_tsfn(&PICK_TSFN, env, callback, "wincPicker");
}

pub fn set_wake_listener(env: NapiEnv, callback: NapiValue) {
    let old = WAKE_TSFN.swap(0, Ordering::AcqRel);
    if old != 0 {
        unsafe {
            napi_release_threadsafe_function(old as *mut c_void, 2);
        }
    }
    let tsfn = make_tsfn(env, callback, "wincWake");
    WAKE_TSFN.store(tsfn, Ordering::Release);
}

/// Installs the ArkTS callback used when Winc needs the system paste button for clipboard auth.
pub fn set_clipboard_listener(env: NapiEnv, callback: NapiValue) {
    let old = CLIPBOARD_TSFN.swap(0, Ordering::AcqRel);
    if old != 0 {
        unsafe {
            napi_release_threadsafe_function(old as *mut c_void, 2);
        }
    }
    let tsfn = make_tsfn(env, callback, "wincClipboard");
    CLIPBOARD_TSFN.store(tsfn, Ordering::Release);
}

/// Inserts text obtained through the ArkTS PasteButton into Winc's current focus.
pub fn submit_clipboard_text(text: &str) {
    with_host(|host| {
        host.winc.paste_clipboard_text(text);
        host.tick_and_present();
    });
}

pub fn tick() {
    with_host(|host| host.tick_and_present());
}

fn wake_host() {
    let tsfn = WAKE_TSFN.load(Ordering::Acquire);
    if tsfn != 0 {
        send_to_js(tsfn, String::new());
    }
}

pub fn set_ime_listener(env: NapiEnv, callback: NapiValue) {
    replace_tsfn(&IME_TSFN, env, callback, "wincIme");
}

pub fn set_system_listener(env: NapiEnv, callback: NapiValue) {
    replace_tsfn(&SYSTEM_TSFN, env, callback, "wincSystem");
}

fn path_to_uri(path: &std::path::Path) -> Option<String> {
    let absolute = std::path::absolute(path).ok()?;
    let text = absolute.to_string_lossy();
    let mut result: *mut c_char = null_mut();
    let status = unsafe {
        OH_FileUri_GetUriFromPath(text.as_ptr() as *const c_char, text.len() as u32, &mut result)
    };
    if status != 0 || result.is_null() {
        return None;
    }
    let uri = unsafe { CStr::from_ptr(result) }.to_string_lossy().into_owned();
    unsafe {
        libc::free(result as *mut c_void);
    }
    Some(uri)
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let mut result: *mut c_char = null_mut();
    let status = unsafe {
        OH_FileUri_GetPathFromUri(uri.as_ptr() as *const c_char, uri.len() as u32, &mut result)
    };
    if status != 0 || result.is_null() {
        log::error(&format!(
            "OH_FileUri_GetPathFromUri failed: status={status}"
        ));
        return None;
    }
    let path = unsafe { CStr::from_ptr(result) }
        .to_string_lossy()
        .into_owned();
    unsafe {
        libc::free(result as *mut c_void);
    }
    Some(PathBuf::from(path))
}

pub fn picker_result(id: u32, uri: &str) {
    let path = if uri.is_empty() {
        None
    } else {
        let converted = uri_to_path(uri);
        if converted.is_none() {
            log::error("could not convert picked URI to a path");
        }
        converted
    };
    with_host(|host| {
        host.winc.picker_result(id, path, uri);
        host.tick_and_present();
    });
}

pub fn register_callbacks(component: *mut c_void) {
    let callbacks = Box::leak(Box::new(XComponentCallback {
        on_surface_created: Some(on_surface_created),
        on_surface_changed: Some(on_surface_changed),
        on_surface_destroyed: Some(on_surface_destroyed),
        dispatch_touch_event: Some(on_touch),
    }));
    let mouse = Box::leak(Box::new(MouseEventCallback {
        dispatch_mouse_event: Some(on_mouse),
        dispatch_hover_event: Some(on_mouse_hover),
    }));
    unsafe {
        let mut failed = Vec::new();
        if OH_NativeXComponent_RegisterCallback(component, callbacks) != 0 {
            failed.push("surface/touch");
        }
        if OH_NativeXComponent_RegisterMouseEventCallback(component, mouse) != 0 {
            failed.push("mouse");
        }
        if OH_NativeXComponent_RegisterKeyEventCallback(component, Some(on_key)) != 0 {
            failed.push("key");
        }
        if OH_NativeXComponent_RegisterOnFrameCallback(component, Some(on_frame)) != 0 {
            failed.push("frame");
        }
        if OH_NativeXComponent_RegisterSurfaceShowCallback(component, Some(on_surface_show)) != 0 {
            failed.push("surface-show");
        }
        if OH_NativeXComponent_RegisterSurfaceHideCallback(component, Some(on_surface_hide)) != 0 {
            failed.push("surface-hide");
        }
        if !failed.is_empty() {
            log::warn(&format!(
                "callback registration failed: {}",
                failed.join(", ")
            ));
        }
    }
}

fn query_size(component: *mut c_void, window: *mut c_void) -> (u64, u64) {
    let mut width = 0u64;
    let mut height = 0u64;
    let status = unsafe {
        OH_NativeXComponent_GetXComponentSize(
            component,
            window as *const c_void,
            &mut width,
            &mut height,
        )
    };
    if status == 0 { (width, height) } else { (0, 0) }
}

unsafe extern "C" fn on_surface_created(component: *mut c_void, window: *mut c_void) {
    let (width, height) = query_size(component, window);
    let window_addr = window as usize;
    if window_addr == 0 {
        log::error("surface created with null window");
        return;
    }
    unsafe {
        let _ = OH_NativeWindow_SetColorSpace(window, COLORSPACE_BT709_FULL);
    }
    log::info(&format!("surface created: {width}x{height} px"));
    if !ensure_host() {
        return;
    }
    with_host(|host| {
        host.set_surface(window_addr, width as u32, height as u32, 0.0);
        host.winc.invalidate();
        host.tick_and_present();
    });
}

unsafe extern "C" fn on_surface_changed(component: *mut c_void, window: *mut c_void) {
    let (width, height) = query_size(component, window);
    let window_addr = window as usize;
    log::info(&format!("surface changed: {width}x{height} px"));
    with_host(|host| {
        host.set_surface(window_addr, width as u32, height as u32, 0.0);
        host.tick_and_present();
    });
}

unsafe extern "C" fn on_surface_destroyed(_component: *mut c_void, _window: *mut c_void) {
    log::info("surface destroyed");
    with_host(|host| {
        host.window = 0;
        host.configured = None;
    });
}

unsafe extern "C" fn on_frame(_component: *mut c_void, _timestamp: u64, _target_timestamp: u64) {
    with_host(|host| host.tick_and_present());
}

unsafe extern "C" fn on_surface_show(_component: *mut c_void, _window: *mut c_void) {
    log::info("surface show");
    with_host(|host| {
        host.winc.invalidate();
        host.tick_and_present();
    });
}

unsafe extern "C" fn on_surface_hide(_component: *mut c_void, _window: *mut c_void) {
    log::info("surface hide");
}

unsafe extern "C" fn on_touch(component: *mut c_void, window: *mut c_void) {
    let mut event: TouchEvent = unsafe { std::mem::zeroed() };
    if unsafe { OH_NativeXComponent_GetTouchEvent(component, window as *const c_void, &mut event) }
        != 0
        || event.num_points == 0
    {
        return;
    }
    let count = (event.num_points as usize).min(event.touch_points.len());
    let mut source = SOURCE_TYPE_UNKNOWN;
    let source_status = unsafe {
        OH_NativeXComponent_GetTouchEventSourceType(
            component,
            event.touch_points[0].id,
            &mut source,
        )
    };
    if source_status == 0 && matches!(source, SOURCE_TYPE_MOUSE | SOURCE_TYPE_TOUCHPAD) {
        // On HarmonyOS mouse/touchpad input also reaches the touch callback; the dedicated
        // mouse callback drives Winc's mouse pipeline (including drag selection).
        return;
    }
    let moving = event.kind == 2;
    with_host(|host| {
        for point in &event.touch_points[..count] {
            host.winc
                .touch(event.kind, point.id.max(0) as u64, point.x, point.y);
        }
        if !moving {
            host.tick_and_present();
        }
    });
}

unsafe extern "C" fn on_mouse(component: *mut c_void, window: *mut c_void) {
    let mut event: MouseEvent = unsafe { std::mem::zeroed() };
    if unsafe { OH_NativeXComponent_GetMouseEvent(component, window as *const c_void, &mut event) }
        != 0
    {
        return;
    }
    let pressed = if event.button & BUTTON_RIGHT != 0 {
        1
    } else if event.button & BUTTON_MIDDLE != 0 {
        2
    } else {
        0
    };
    let moving = event.action == MOUSE_MOVE;
    with_host(|host| {
        match event.action {
            MOUSE_PRESS => {
                host.mouse_button = pressed;
                host.mouse_x = event.x;
                host.mouse_y = event.y;
                host.winc.pointer_move(event.x, event.y);
                host.winc.pointer_down(pressed);
            }
            MOUSE_RELEASE => {
                // Real mouse/trackpad release events may carry button=0 (NONE) and may
                // report (0, 0) coordinates. Keep the last pointer position so release-
                // triggered actions (tab close button, alert buttons, window controls)
                // still match the region pressed.
                let released = if event.button == 0 {
                    host.mouse_button
                } else {
                    pressed
                };
                host.mouse_button = 0;
                let (x, y) = if event.x == 0.0 && event.y == 0.0 {
                    (host.mouse_x, host.mouse_y)
                } else {
                    host.mouse_x = event.x;
                    host.mouse_y = event.y;
                    (event.x, event.y)
                };
                host.winc.pointer_move(x, y);
                host.winc.pointer_up(released);
            }
            MOUSE_CANCEL => {
                let released = host.mouse_button;
                host.mouse_button = 0;
                host.winc.pointer_up(released);
            }
            MOUSE_MOVE => {
                host.mouse_x = event.x;
                host.mouse_y = event.y;
                host.winc.pointer_move(event.x, event.y);
            }
            _ => {}
        }
        // High-frequency moves are presented on the next display refresh (onFrame).
        if !moving {
            host.tick_and_present();
        }
    });
}

unsafe extern "C" fn on_mouse_hover(_component: *mut c_void, is_hover: bool) {
    if !is_hover {
        with_host(|host| {
            host.winc.pointer_left();
            host.tick_and_present();
        });
    }
}

unsafe extern "C" fn on_key(component: *mut c_void, _window: *mut c_void) {
    let mut event: *mut c_void = null_mut();
    if unsafe { OH_NativeXComponent_GetKeyEvent(component, &mut event) } != 0 || event.is_null() {
        return;
    }
    let mut action = -1;
    let mut code = -1;
    let mut modifiers = 0u64;
    unsafe {
        let _ = OH_NativeXComponent_GetKeyEventAction(event, &mut action);
        let _ = OH_NativeXComponent_GetKeyEventCode(event, &mut code);
        let _ = OH_NativeXComponent_GetKeyEventModifierKeyStates(event, &mut modifiers);
    }
    log::info(&format!("xcomponent-key code={code} action={action} mods={modifiers}"));
    key_event(code, action, modifiers);
}

fn wait_fence(fence_fd: i32) -> bool {
    if fence_fd < 0 {
        return true;
    }
    let mut poll_fd = libc::pollfd {
        fd: fence_fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let result = loop {
        let result = unsafe { libc::poll(&mut poll_fd, 1, 3000) };
        if result < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        break result;
    };
    unsafe {
        libc::close(fence_fd);
    }
    result > 0
}

fn present(
    window: *mut c_void,
    snapshot: &winc_app::Snapshot,
    configured: &mut Option<(u32, u32)>,
) -> Result<(), String> {
    let width = snapshot.width;
    let height = snapshot.height;
    if width == 0 || height == 0 {
        return Err("empty snapshot".to_owned());
    }
    if *configured != Some((width, height)) {
        let geometry = unsafe {
            OH_NativeWindow_NativeWindowHandleOpt(
                window,
                SET_BUFFER_GEOMETRY,
                width as i32,
                height as i32,
            )
        };
        let format =
            unsafe { OH_NativeWindow_NativeWindowHandleOpt(window, SET_FORMAT, FORMAT_BGRA_8888) };
        if geometry != 0 || format != 0 {
            return Err(format!(
                "configure buffer failed: geometry={geometry}, format={format}"
            ));
        }
        *configured = Some((width, height));
    }

    let mut fence_fd = -1;
    let mut buffer: *mut c_void = null_mut();
    let status =
        unsafe { OH_NativeWindow_NativeWindowRequestBuffer(window, &mut buffer, &mut fence_fd) };
    if status != 0 || buffer.is_null() {
        if fence_fd >= 0 {
            unsafe {
                libc::close(fence_fd);
            }
        }
        return Err(format!("RequestBuffer failed: status={status}"));
    }
    if !wait_fence(fence_fd) {
        unsafe {
            OH_NativeWindow_NativeWindowAbortBuffer(window, buffer);
        }
        return Err("release fence timeout".to_owned());
    }
    let handle_ptr = unsafe { OH_NativeWindow_GetBufferHandleFromNative(buffer) };
    if handle_ptr.is_null() {
        unsafe {
            OH_NativeWindow_NativeWindowAbortBuffer(window, buffer);
        }
        return Err("null BufferHandle".to_owned());
    }
    let handle = unsafe { &*handle_ptr };
    let dst_w = handle.width.max(0) as usize;
    let dst_h = handle.height.max(0) as usize;
    let stride = if handle.stride > 0 {
        handle.stride as usize
    } else {
        dst_w * 4
    };
    let min_size = stride.saturating_mul(dst_h);
    let map_len = (handle.size.max(0) as usize).max(min_size);
    if dst_w == 0 || dst_h == 0 || stride < dst_w * 4 || handle.fd < 0 || map_len == 0 {
        unsafe {
            OH_NativeWindow_NativeWindowAbortBuffer(window, buffer);
        }
        return Err(format!(
            "invalid buffer handle: {}x{} stride={} size={} format={} fd={}",
            handle.width, handle.height, handle.stride, handle.size, handle.format, handle.fd
        ));
    }
    let format = handle.format;

    let mapped = unsafe {
        libc::mmap(
            handle.vir_addr,
            map_len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            handle.fd,
            0,
        )
    };
    if mapped == libc::MAP_FAILED {
        let err = std::io::Error::last_os_error();
        unsafe {
            OH_NativeWindow_NativeWindowAbortBuffer(window, buffer);
        }
        return Err(format!("mmap failed: {err}"));
    }

    let copy_w = (width as usize).min(dst_w);
    let copy_h = (height as usize).min(dst_h);
    let src_stride = width as usize * 4;
    let src = snapshot.pixels.as_ptr() as *const u8;
    let dst = mapped as *mut u8;
    let rgba_order = matches!(format, FORMAT_RGBA_8888 | FORMAT_RGBX_8888);
    unsafe {
        for y in 0..copy_h {
            let src_row = src.add(y * src_stride);
            let dst_row = dst.add(y * stride);
            if rgba_order {
                for x in 0..copy_w {
                    let pixel = *(src_row.add(x * 4) as *const u32);
                    let [b, g, r, _] = pixel.to_le_bytes();
                    let bytes = [r, g, b, 0xff];
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst_row.add(x * 4), 4);
                }
            } else {
                std::ptr::copy_nonoverlapping(src_row, dst_row, copy_w * 4);
            }
        }
        let _ = libc::munmap(mapped, map_len);
    }

    let region = Region {
        rects: null_mut(),
        rect_number: 0,
    };
    let status = unsafe { OH_NativeWindow_NativeWindowFlushBuffer(window, buffer, -1, region) };
    if status != 0 {
        unsafe {
            OH_NativeWindow_NativeWindowAbortBuffer(window, buffer);
        }
        return Err(format!("FlushBuffer failed: status={status}"));
    }
    Ok(())
}
