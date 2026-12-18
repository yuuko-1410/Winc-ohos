//! HarmonyOS platform host for Winc (`libwinc_ohos.so`).
//!
//! ArkTS loads this Node-API module and hosts an `XComponent` with `libraryname: 'winc_ohos'`.
//! The module owns the Winc `OhosHost` (shared editor UI + offscreen `cpui-render` target),
//! forwards XComponent input, and presents the rendered snapshot into the NativeWindow buffer
//! queue. All UI and editor logic remain in Winc's shared crates.

#![cfg(target_env = "ohos")]
#![allow(unsafe_code, missing_docs, clippy::undocumented_unsafe_blocks)]

mod ffi;
mod host;
mod log;
mod napi;

#[used]
#[unsafe(link_section = ".init_array")]
static REGISTER_NAPI_MODULE: extern "C" fn() = napi::register_module;

/// Entry point for the HarmonyOS native child process that runs the terminal helper.
///
/// The parent side starts us with `libwinc_ohos.so:Main` and passes a Unix socket fd named
/// `wincpty` through `NativeChildProcess_Args::fdList`; the helper runs on that fd.
#[cfg(target_env = "ohos")]
#[unsafe(no_mangle)]
pub extern "C" fn Main(args: ffi::NativeChildProcessArgs) {
    use std::ffi::CStr;

    let mut fd = -1;
    // SAFETY: `args.fd_list` is owned by the child-process startup and remains valid during Main.
    unsafe {
        let mut node = args.fd_list.head;
        while !node.is_null() {
            let name = (*node).fd_name;
            if !name.is_null() && CStr::from_ptr(name).to_bytes() == b"wincpty" {
                fd = (*node).fd;
                break;
            }
            if fd < 0 {
                fd = (*node).fd;
            }
            node = (*node).next;
        }
    }
    if fd < 0 {
        log::error("child process: missing wincpty fd");
        return;
    }
    if let Err(error) = winc_pty::helper::run_on_fd(fd) {
        log::error(&format!("child process helper failed: {error}"));
    }
}
