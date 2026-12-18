//! Node-API exports for ArkTS (`import native from 'libwinc_ohos.so'`).

use std::ffi::c_void;
use std::os::raw::c_char;
use std::ptr::null_mut;

use crate::ffi::{
    NapiCallback, NapiCallbackInfo, NapiEnv, NapiModule, NapiValue, napi_create_function,
    napi_create_string_utf8, napi_get_cb_info, napi_get_named_property, napi_get_undefined,
    napi_get_value_double, napi_get_value_string_utf8, napi_module_register,
    napi_set_named_property, napi_unwrap,
};
use crate::{host, log};

static MODULE: NapiModule = NapiModule {
    nm_version: 1,
    nm_flags: 0,
    nm_filename: c"libwinc_ohos.so".as_ptr(),
    nm_register_func: Some(module_init),
    nm_modname: c"winc_ohos".as_ptr(),
    nm_priv: null_mut(),
    reserved: [null_mut(); 4],
};

pub(crate) extern "C" fn register_module() {
    unsafe {
        napi_module_register(&MODULE as *const NapiModule as *mut NapiModule);
    }
}

extern "C" fn module_init(env: NapiEnv, exports: NapiValue) -> NapiValue {
    define(env, exports, "start", js_start);
    define(env, exports, "setDensity", js_set_density);
    define(env, exports, "resize", js_resize);
    define(env, exports, "axis", js_axis);
    define(env, exports, "saveSession", js_save_session);
    define(env, exports, "version", js_version);
    define(env, exports, "setPickerListener", js_set_picker_listener);
    define(env, exports, "setWakeListener", js_set_wake_listener);
    define(env, exports, "setClipboardListener", js_set_clipboard_listener);
    define(env, exports, "submitClipboardText", js_submit_clipboard_text);
    define(env, exports, "tick", js_tick);
    define(env, exports, "pickerResult", js_picker_result);
    define(env, exports, "setImeListener", js_set_ime_listener);
    define(env, exports, "setSystemListener", js_set_system_listener);
    define(env, exports, "setComposing", js_set_composing);
    define(env, exports, "imePreedit", js_ime_preedit);
    define(env, exports, "imeCommit", js_ime_commit);
    define(env, exports, "keyEvent", js_key_event);

    let mut instance = null_mut();
    let status = unsafe {
        napi_get_named_property(
            env,
            exports,
            c"__NATIVE_XCOMPONENT_OBJ__".as_ptr(),
            &mut instance,
        )
    };
    if status == 0 && !instance.is_null() {
        let mut component: *mut c_void = null_mut();
        let status = unsafe { napi_unwrap(env, instance, &mut component) };
        if status == 0 && !component.is_null() {
            host::register_callbacks(component);
            log::info("XComponent callbacks registered");
        } else {
            log::error("napi_unwrap(__NATIVE_XCOMPONENT_OBJ__) failed");
        }
    } else {
        log::warn("module init without __NATIVE_XCOMPONENT_OBJ__");
    }

    exports
}

fn define(env: NapiEnv, exports: NapiValue, name: &str, callback: NapiCallback) {
    let name = format!("{name}\0");
    let mut function = null_mut();
    let status = unsafe {
        napi_create_function(
            env,
            name.as_ptr() as *const c_char,
            name.len() - 1,
            Some(callback),
            null_mut(),
            &mut function,
        )
    };
    if status == 0 {
        unsafe {
            napi_set_named_property(env, exports, name.as_ptr() as *const c_char, function);
        }
    }
}

fn undefined(env: NapiEnv) -> NapiValue {
    let mut value = null_mut();
    unsafe {
        napi_get_undefined(env, &mut value);
    }
    value
}

fn argv(env: NapiEnv, info: NapiCallbackInfo) -> ([NapiValue; 8], usize) {
    let mut values = [null_mut(); 8];
    let mut argc = values.len();
    let status = unsafe {
        napi_get_cb_info(
            env,
            info,
            &mut argc,
            values.as_mut_ptr(),
            null_mut(),
            null_mut(),
        )
    };
    if status != 0 {
        argc = 0;
    }
    (values, argc)
}

fn arg_string(env: NapiEnv, argv: &[NapiValue; 8], argc: usize, index: usize) -> Option<String> {
    if argc <= index || argv[index].is_null() {
        return None;
    }
    let mut len = 0usize;
    if unsafe { napi_get_value_string_utf8(env, argv[index], null_mut(), 0, &mut len) } != 0 {
        return None;
    }
    let mut buf = vec![0u8; len + 1];
    let mut written = 0usize;
    if unsafe {
        napi_get_value_string_utf8(
            env,
            argv[index],
            buf.as_mut_ptr() as *mut c_char,
            buf.len(),
            &mut written,
        )
    } != 0
    {
        return None;
    }
    buf.truncate(written);
    String::from_utf8(buf).ok()
}

fn arg_double(env: NapiEnv, argv: &[NapiValue; 8], argc: usize, index: usize) -> Option<f64> {
    if argc <= index || argv[index].is_null() {
        return None;
    }
    let mut value = 0.0;
    (unsafe { napi_get_value_double(env, argv[index], &mut value) } == 0).then_some(value)
}

extern "C" fn js_start(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    let dir = arg_string(env, &argv, argc, 0).unwrap_or_default();
    let density = arg_double(env, &argv, argc, 1).unwrap_or(1.0);
    host::start(&dir, density);
    undefined(env)
}

extern "C" fn js_set_density(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    if let Some(density) = arg_double(env, &argv, argc, 0) {
        host::set_density(density);
    }
    undefined(env)
}

extern "C" fn js_resize(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    if let (Some(width), Some(height), Some(density)) = (
        arg_double(env, &argv, argc, 0),
        arg_double(env, &argv, argc, 1),
        arg_double(env, &argv, argc, 2),
    ) {
        host::resize(width, height, density);
    }
    undefined(env)
}

extern "C" fn js_axis(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    if let (Some(dx), Some(dy), Some(x), Some(y), Some(phase), Some(wheel)) = (
        arg_double(env, &argv, argc, 0),
        arg_double(env, &argv, argc, 1),
        arg_double(env, &argv, argc, 2),
        arg_double(env, &argv, argc, 3),
        arg_double(env, &argv, argc, 4),
        arg_double(env, &argv, argc, 5),
    ) {
        host::axis(
            dx as f32,
            dy as f32,
            x as f32,
            y as f32,
            phase as i32,
            wheel != 0.0,
        );
    }
    undefined(env)
}

extern "C" fn js_save_session(_env: NapiEnv, _info: NapiCallbackInfo) -> NapiValue {
    host::save_session();
    undefined(_env)
}

extern "C" fn js_set_wake_listener(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    if argc > 0 && !argv[0].is_null() {
        host::set_wake_listener(env, argv[0]);
    }
    undefined(env)
}

extern "C" fn js_tick(env: NapiEnv, _info: NapiCallbackInfo) -> NapiValue {
    host::tick();
    undefined(env)
}

extern "C" fn js_set_clipboard_listener(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    if argc > 0 && !argv[0].is_null() {
        host::set_clipboard_listener(env, argv[0]);
    }
    undefined(env)
}

extern "C" fn js_submit_clipboard_text(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    let text = arg_string(env, &argv, argc, 0).unwrap_or_default();
    host::submit_clipboard_text(&text);
    undefined(env)
}

extern "C" fn js_set_picker_listener(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    if argc > 0 && !argv[0].is_null() {
        host::set_picker_listener(env, argv[0]);
    }
    undefined(env)
}

extern "C" fn js_picker_result(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    let id = arg_double(env, &argv, argc, 0).unwrap_or(0.0) as u32;
    let uri = arg_string(env, &argv, argc, 1).unwrap_or_default();
    host::picker_result(id, &uri);
    undefined(env)
}

extern "C" fn js_set_system_listener(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    if argc > 0 && !argv[0].is_null() {
        host::set_system_listener(env, argv[0]);
    }
    undefined(env)
}

extern "C" fn js_set_ime_listener(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    if argc > 0 && !argv[0].is_null() {
        host::set_ime_listener(env, argv[0]);
    }
    undefined(env)
}

extern "C" fn js_set_composing(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    let composing = arg_double(env, &argv, argc, 0).unwrap_or(0.0) != 0.0;
    host::set_ime_composing(composing);
    undefined(env)
}

extern "C" fn js_ime_preedit(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    let text = arg_string(env, &argv, argc, 0).unwrap_or_default();
    host::ime_preedit(&text);
    undefined(env)
}

extern "C" fn js_ime_commit(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    let text = arg_string(env, &argv, argc, 0).unwrap_or_default();
    host::ime_commit(&text);
    undefined(env)
}

extern "C" fn js_key_event(env: NapiEnv, info: NapiCallbackInfo) -> NapiValue {
    let (argv, argc) = argv(env, info);
    let code = arg_double(env, &argv, argc, 0).unwrap_or(-1.0) as i32;
    let action = arg_double(env, &argv, argc, 1).unwrap_or(1.0) as i32;
    let modifiers = arg_double(env, &argv, argc, 2).unwrap_or(0.0) as u64;
    host::key_event(code, action, modifiers);
    undefined(env)
}

extern "C" fn js_version(env: NapiEnv, _info: NapiCallbackInfo) -> NapiValue {
    let text = b"winc_ohos 0.1.0\0";
    let mut out = null_mut();
    let status = unsafe {
        napi_create_string_utf8(
            env,
            text.as_ptr() as *const c_char,
            text.len() - 1,
            &mut out,
        )
    };
    if status == 0 { out } else { undefined(env) }
}
