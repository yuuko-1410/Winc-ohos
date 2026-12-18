# Winc on HarmonyOS (OHOS)

This directory is the HarmonyOS platform layer for Winc. It keeps Winc's shared editor,
syntax, preview, LSP, Git, terminal and UI code in `crates/` and adds only the platform host
needed to run it on HarmonyOS.

## How it works

```text
ohos/entry (ArkTS)
  XComponent(libraryname = winc_ohos)
        │ surface / touch / mouse / scroll
        ▼
ohos/native (Rust cdylib: libwinc_ohos.so)
  Node-API exports + XComponent callbacks + NativeWindow presentation
        │
        ▼
crates/winc-app/src/app/ohos.rs (OhosHost)
  App + offscreen cpui-render Renderer, no winit event loop
        │
        ▼
Shared Winc crates (winc-editor, winc-syntax, winc-preview, cpui-render, ...)
```

- The normal desktop event loop is winit-based. On HarmonyOS, ArkUI creates the window and
  surface, so `OhosHost` drives the same `App` directly: `App::tick`, `App::redraw`, the normal
  mouse/touch handlers and an offscreen `cpui_render::Renderer`.
- `libwinc_ohos.so` owns the Node-API module, receives XComponent callbacks and copies each
  completed snapshot into the `OHNativeWindow` buffer queue (BGRA_8888, or RGBA_8888 with
  conversion).
- Winc's shared UI and editor code are reused unchanged; the only changes in `winc-app` are the
  small `ohos` host module, OHOS system fonts in `font_set`, and visibility needed to call the
  existing redraw/input methods.
- HarmonyOS has no fontconfig and CPUI's Unix fallback does not scan `/system/fonts`, so the
  OHOS font set explicitly uses `HarmonyOS_Sans_SC.ttf` and `NotoSansMono[wdth,wght].ttf`.

## Build

Requirements: Rust with `aarch64-unknown-linux-ohos` std, HarmonyOS native SDK with
`llvm/bin/clang` and `sysroot`, and a connected HarmonyOS device.

```sh
# From the Winc repository root
./ohos/build-rust.sh
cd ohos
devecocli build
devecocli run
```

`build-rust.sh` compiles `winc-ohos` with the `ohos` Cargo profile (release optimisations, no fat
LTO), links a static `_Unwind_*` stub because the app sandbox has no `libunwind.so`, and installs
`entry/libs/arm64-v8a/libwinc_ohos.so`.

Expected `NEEDED` libraries:

```text
libc.so libace_napi.z.so libace_ndk.z.so libnative_window.so libhilog_ndk.z.so libohfileuri.so
libpasteboard.so libudmf.so libohfileshare.so libchild_process.so
```

Release packaging is also available from the repository root:

```sh
bash release/ohos/package.sh
```

It produces `release/out/ohos/Winc-<version>-ohos-arm64.hap`; see `release/ohos/README.md`.

## Verification status

Verified on `HUAWEI MateBook Pro S` (API 26, 2in1, arm64, density 1.90):

- Winc's full editor UI renders on OHOS (file tree, tabs, status bar, dark theme, Markdown
  preview, Rust syntax highlighting, line numbers, outline, minimap toggle, etc.).
- The start view is shown on launch; **Open File**, **Open Folder** and save dialogs are
  bridged through ArkTS `DocumentViewPicker` and the picked URI is converted to a real path
  with `OH_FileUri_GetPathFromUri`.
- Picked file/folder URI permissions are persisted through `OH_FileShare_PersistPermission`
  (with the `ohos.permission.FILE_ACCESS_PERSIST` permission), recorded in
  `state/winc/persisted_uris.tsv`, and activated on launch with
  `OH_FileShare_ActivatePermission`. After restarting the app, the last folder and its session
  restore automatically without reopening the picker.
- Picker requests carry per-purpose suffix filters (projects, settings, themes, keymaps,
  background images, plugin inputs) and save dialogs carry suffix choices.
- Opening a host directory through the folder picker works, including the file tree, tabs and
  editor. Switching tabs and files by mouse/touch click works.
- Settings, themes, recent workspaces/files, session state (last workspace, open tabs) and
  unsaved-document backups persist under the app's `filesDir`: Winc's XDG/HOME directories are
  mapped to `filesDir/{config,state,cache,data,home}` so `config/winc/config.json` and
  `state/winc/state.json` are loaded at launch and written back on changes/background.
- Touch events are forwarded to Winc's full touch gesture recognizer (tap, scroll, long press,
  pinch), and mouse events go through Winc's existing mouse handlers. Winc's
  `touch_blocks_mouse` guard is honoured so duplicated promoted mouse events do not double-click.
- Window resize/maximise sends `OnSurfaceChanged`; the offscreen target is recreated at the
  exact surface pixel size.
- Keyboard input is connected: XComponent key events cover non-text navigation when the
  editor is not focused, while a hidden ArkTS `TextInput` positioned at Winc's caret provides
  printable keys and real IME composition/commit (Chinese input) to Winc's `ImeState`.
- Mouse-wheel angles and touchpad pixel deltas are mapped to Winc's `LineDelta` /
  `PixelDelta` scroll paths. Winc's smooth wheel glide is enabled on OHOS, and scroll/move
  input is presented on the XComponent `onFrame` display callback (one frame per refresh)
  instead of rendering synchronously for every input event.
- HarmonyOS dispatches mouse/touchpad input to both the touch and mouse callbacks. Touch
  callbacks whose source is `MOUSE` or `TOUCHPAD` are filtered out so Winc's touch gesture
  recognizer no longer consumes them; mouse/trackpad clicks, drags, drag-selection, tab/file
  dragging and scrollbar drags go through Winc's mouse pipeline. Touchscreen finger gestures
  still use Winc's touch recognizer.

## Current limitations / next steps

- **Clipboard.** Plain text, HTML read and file-URI clipboard entries are bridged to OHOS
  `libpasteboard`/`libudmf` (`OH_Pasteboard_SetData`/`GetData`). Copying works across apps via
  the system pasteboard; an in-process fallback keeps copy/paste working inside Winc. Cross-app
  clipboard reads are restricted by HarmonyOS API 12+ (`ohos.permission.READ_PASTEBOARD`); a
  locally signed profile can use the system `PasteButton` control for temporary authorization,
  while fully silent direct paste requires a signing profile with the `READ_PASTEBOARD` ACL.
  Clipboard images and cross-app paste of content copied in other apps still need further work.
- **IME/keyboard edge cases.** Winc's local `KeyEvent` abstraction replaces winit's
  non-constructible `KeyEvent` on OHOS; basic Latin input, Shift, navigation keys, Enter,
  Backspace and IME commit are wired. Some desktop-only combinations (e.g. terminal control
  keys) still need explicit bridging.
- Some Winc system integrations (clipboard, notifications, external updates, tray/dock, native
  menus, drag out, accessibility) are desktop-specific and are not yet bridged to ArkTS. Actions
  that need them may do nothing or fall back to Winc's in-app behavior.
- Winc's own winit window controls (traffic lights/title bar dragging) are inactive because the
  OS window decorations are used; this is intentional for the XComponent host.
- Background tasks currently run synchronously (`App` is constructed with no winit
  `EventLoopProxy`). For large files, Git/LSP and terminals, a native event queue + wake
  mechanism should replace the missing proxy.
- The `ohos` Cargo profile is optimized for iteration (no fat LTO); the packaged `.so` is ~31 MB
  stripped (~48 MB before strip/HAP packaging). A release profile and desktop-specific feature
  trimming can reduce size considerably.
- Only arm64-v8a is built. Other ABIs and phone/tablet form factors are untested.
- `ohos/build-profile.json5` is machine-local and ignored by Git because it contains absolute
  signing paths and passwords. Create your own signing config in that file (a normal debug
  profile is enough for local device testing) before building; do not commit it.
