//! HarmonyOS host for Winc.
//!
//! Winc's normal desktop event loop is winit-based. On HarmonyOS the window and input come
//! from ArkUI's XComponent, so this module drives the same [`App`] directly with an offscreen
//! [`cpui_render::Renderer`] and forwards touch/mouse input to the existing handlers. The
//! resulting snapshot is presented by `libwinc_ohos.so` through the XComponent NativeWindow.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cpui_render::{Color, Renderer, Snapshot};
use winit::dpi::PhysicalPosition;
use winit::event::{DeviceId, ElementState, Ime, MouseButton, MouseScrollDelta, Touch, TouchPhase};
use winit::keyboard::{
    Key, KeyCode as WinitKeyCode, KeyLocation, ModifiersState, NamedKey, NativeKey, NativeKeyCode,
    PhysicalKey,
};

use super::*;
use crate::key_event::KeyEvent;
use crate::theme::Themes;

mod uri_store;

thread_local! {
    static PENDING_PICKS: RefCell<Vec<Pick>> = const { RefCell::new(Vec::new()) };
    static PENDING_SYSTEM_ACTIONS: RefCell<Vec<OhosSystemAction>> =
        const { RefCell::new(Vec::new()) };
}

/// Events sent from background threads back to the single HarmonyOS window.
static OHOS_EVENTS: Mutex<VecDeque<crate::winc::Envelope>> =
    Mutex::new(VecDeque::new());

/// Queue an event and wake the ArkTS UI thread so it calls `tick`.
pub(crate) fn queue_user_event(envelope: crate::winc::Envelope) {
    OHOS_EVENTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back(envelope);
    crate::ohos_wake();
}

/// A system action requested by Winc's shared code and executed by the ArkTS host.
pub enum OhosSystemAction {
    /// Open a URL in the default browser.
    OpenUrl(String),
    /// Open a local file with the system default application.
    OpenPath(PathBuf),
    /// Show a file or folder in the system file manager.
    Reveal(PathBuf),
    /// Move a file or folder to the system trash.
    Trash(PathBuf),
}

/// Queue a system action for the ArkTS host.
pub(crate) fn queue_system_action(action: OhosSystemAction) {
    PENDING_SYSTEM_ACTIONS.with(|queue| queue.borrow_mut().push(action));
}

/// IME state sent to the ArkTS overlay.
pub struct OhosImeState {
    /// Whether Winc currently accepts text/IME input.
    pub active: bool,
    /// Candidate/caret area in logical pixels (ArkTS vp).
    pub x: f32,
    /// Candidate/caret y.
    pub y: f32,
    /// Caret width.
    pub w: f32,
    /// Caret height.
    pub h: f32,
}

/// A file/folder picker request queued for the ArkTS host.
pub struct OhosPickRequest {
    /// Request id used to route the picker result back.
    pub id: u32,
    /// `"file"`, `"folder"` or `"save"`.
    pub mode: String,
    /// Suggested file name for save dialogs.
    pub name: String,
    /// Comma-separated file suffix filter (for example `.json,.jsonc`), empty for no filter.
    pub filters: String,
}

/// Queue a Winc file picker request for the HarmonyOS host.
pub(crate) fn queue_pick(kind: Pick) {
    PENDING_PICKS.with(|queue| queue.borrow_mut().push(kind));
}

/// Owns one Winc [`App`] and drives it without winit's event loop.
pub struct OhosHost {
    app: App,
    width_px: u32,
    height_px: u32,
    density: f32,
    pending_picks: HashMap<u32, Pick>,
    next_pick_id: u32,
    pressed_keys: HashSet<i32>,
    /// Whether ArkTS reported an active IME composition (preview text).
    ark_composing: bool,
    uri_store: Option<PathBuf>,
}

impl OhosHost {
    /// Creates the host, loads persisted configuration/state and restores the previous session.
    pub fn new(_files_dir: &str) -> Option<Self> {
        crate::ohos_git::install();
        winc_config::set_settings_sections(winc_lsp::settings_section);

        // Interface language follows the device locale unless configured.
        let system = winc_i18n::Locale::system();
        winc_i18n::set_locale(system);
        let config_path = winc_config::config_path();
        let (config, mut problems, source) = config_path
            .as_deref()
            .map(Config::load_with_source)
            .unwrap_or_default();
        let locale = config.language.unwrap_or_default().resolve();
        crate::set_locale(locale);
        winc_core::movement::set_word_separators(config.word_separators.as_deref());
        let shortcuts = crate::keymap::install_from(&config);
        if let Some(path) = &config_path {
            if locale != system && !problems.is_empty() && !source.is_empty() {
                problems = Config::parse_at(path, &source, false).1;
            }
            crate::keymap::locate_shortcuts(path, &source, &mut problems, shortcuts);
        }
        drop(source);
        super::install_extension_languages(&config);
        super::remote::hosts::install(&config);
        for problem in &problems {
            eprintln!("winc-ohos: {problem}");
        }
        crate::set_encoding_region();

        let state_path = winc_config::state_path();
        let state = state_path
            .as_deref()
            .map(winc_config::State::load_from)
            .unwrap_or_default();
        let uri_store = state_path
            .as_deref()
            .and_then(|path| path.parent())
            .map(|dir| dir.join("persisted_uris.tsv"));
        if let Some(store) = &uri_store {
            uri_store::activate_all(store);
        }
        let backup_root = state_path
            .as_deref()
            .and_then(|path| path.parent())
            .map(|dir| dir.join("backups"));

        let set = super::font_set(&config);
        let fonts = match super::new_font_system(&set) {
            Ok(fonts) => fonts,
            Err(error) => {
                eprintln!("winc-ohos: failed to load fonts: {error}");
                return None;
            }
        };
        winc_editor::proxy::configure(&config);

        let mut editor = Editor::default();
        editor.tab_width = config.tab_width.unwrap_or(editor.tab_width);
        editor.preview_defaults = super::preview::images::preview_defaults(&state);

        // Restore the last workspace/session before creating the App, like the desktop startup.
        let restore_folder = config.restore_folder != Some(false);
        let last = if restore_folder {
            state.last.clone().or_else(|| state.others.first().cloned())
        } else {
            None
        };
        let mut last_project = None;
        let mut restored_folder = false;
        let session = match last.as_deref() {
            Some(last) if super::workspace::project::is_project(last) => {
                last_project = Some(last.to_path_buf());
                None
            }
            Some(last) => {
                if let Some(session) = state.session_for(last) {
                    if crate::open_session_folder(&mut editor, session) {
                        restored_folder = true;
                        Some(session)
                    } else {
                        None
                    }
                } else if winc_backend::fs::is_dir(last) && editor.open_folder(last).is_ok() {
                    restored_folder = true;
                    None
                } else {
                    None
                }
            }
            None => None,
        };
        let restored = super::restore_at_launch(&mut editor, session, backup_root.as_deref());

        let themes_dir = winc_config::themes_dir();
        let (themes, theme_problems) = Themes::load(themes_dir.as_deref());
        for problem in &theme_problems {
            eprintln!("winc-ohos: {problem}");
        }
        let themes = Arc::new(themes);

        let mut app = App::new(
            editor,
            Some(crate::winc::WindowProxy::ohos()),
            Bench::from_env(),
            config,
            fonts,
            themes,
        );
        // The XComponent frame callback fires on every display refresh, so redraw animations and
        // smooth scrolling on every frame instead of being limited by a 60 Hz timer.
        app.frame.frame_interval = Duration::from_millis(4);
        app.watch_git_output();
        app.store.config_path = config_path;
        app.config_notice(&problems);
        app.git
            .commit
            .set_flat(!app.config.git_commit_tree.unwrap_or(state.commit_tree));
        let sort = super::CommitSort::from_key(&state.commit_sort);
        app.git.commit.set_sort(sort);
        app.editor.diff_unified = app.config.diff_inline == Some(true);
        app.editor
            .set_align_columns(app.config.align_columns != Some(false));
        app.editor
            .set_render_controls(app.render_control_characters());
        app.editor.diff_collapse = app.config.diff_collapse_unchanged != Some(false);
        app.editor.diff_indent_heuristic = app.config.diff_indent_heuristic != Some(false);
        app.state = state;
        app.store.state_path = state_path;
        app.backup.root = backup_root;
        if restored_folder {
            app.restore_launch_group();
        }
        app.restore_text_places();
        app.restore_panel_width();
        app.load_at_launch(Vec::new());
        app.adopt_restored(restored);
        app.reveal_restored();
        if let Some(file) = last_project {
            app.open_folder_now(&file);
        }
        if app.store.state_path.is_some() {
            app.note_version();
        }
        app.remember_workspace();
        app.show_startup_view();

        Some(Self {
            app,
            width_px: 0,
            height_px: 0,
            density: 1.0,
            pending_picks: HashMap::new(),
            next_pick_id: 1,
            pressed_keys: HashSet::new(),
            ark_composing: false,
            uri_store,
        })
    }

    /// Returns the physical/logical scale currently used for input conversion.
    pub fn density(&self) -> f32 {
        if self.density > 0.01 {
            self.density
        } else {
            1.0
        }
    }

    /// Resizes the offscreen framebuffer to match the XComponent surface in physical pixels.
    pub fn set_size(&mut self, width_px: u32, height_px: u32, density: f32) {
        if width_px == 0 || height_px == 0 || !density.is_finite() || density <= 0.0 {
            return;
        }
        if self.width_px == width_px
            && self.height_px == height_px
            && (self.density - density).abs() < 0.001
        {
            return;
        }
        self.width_px = width_px;
        self.height_px = height_px;
        self.density = density;

        // +0.5 physical pixel compensates for CPUI renderer's truncating conversion, so the
        // snapshot dimensions match the surface pixel-for-pixel.
        let logical_w = (width_px as f32 + 0.5) / density;
        let logical_h = (height_px as f32 + 0.5) / density;
        let set = crate::app::font_set(&self.app.config);
        let mut renderer =
            match Renderer::offscreen_with(logical_w, logical_h, density, Color::hex(0), &set) {
                Ok(renderer) => renderer,
                Err(error) => {
                    eprintln!("winc-ohos: failed to create offscreen renderer: {error}");
                    return;
                }
            };
        renderer.set_font_system(self.app.frame.fonts.clone());
        renderer.set_background(self.app.palette.frame_bg);
        renderer.set_zoom(self.app.zoom());

        self.app.frame.renderer = Some(renderer);
        self.app.window.minimized = false;
        self.app.window.occluded = false;
        self.app.window.hidden = false;
        self.app.frame.next_frame = None;
        self.app.measure_fonts();
        self.app.relayout();
        self.app.clamp_scroll();
        self.app.frame.dirty = true;
    }

    /// Processes events queued by background threads on the UI thread.
    pub fn poll_events(&mut self) {
        loop {
            let event = OHOS_EVENTS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front();
            let Some(envelope) = event else {
                break;
            };
            self.app.handle_event(envelope.event);
            self.app.settle_focus();
        }
    }

    /// Advances Winc's timers/animations and redraws when needed. Returns true when a new frame
    /// was presented into the offscreen snapshot.
    pub fn render_if_needed(&mut self) -> bool {
        if self.app.frame.renderer.is_none() {
            return false;
        }
        let now = Instant::now();
        let wake = self.app.tick();
        let frame_due = self.app.frame.next_frame.is_some_and(|at| now >= at);
        let wake_due = wake.is_some_and(|at| now >= at);
        if !self.app.frame.dirty && !frame_due && !wake_due {
            return false;
        }
        let before = self.app.frame.presented;
        self.app.redraw();
        self.app.frame.presented != before
    }

    /// Marks the whole interface for a full redraw (for example after the surface was recreated).
    pub fn invalidate(&mut self) {
        self.app.frame.dirty = true;
    }

    /// Processes pending terminal-helper messages on the HarmonyOS UI thread.
    pub fn poll_terminal(&mut self) {
        self.app.poll_terminal();
        if let Some((_ok, message)) = crate::ohos_fusion::take_test_result() {
            self.app.flash(message);
            self.invalidate();
        }
    }

    /// Inserts text obtained through the system paste control into the current focus.
    pub fn paste_clipboard_text(&mut self, text: &str) {
        self.app.ohos_clipboard_text(text.to_owned());
        self.invalidate();
    }

    /// Applies a newly saved terminal configuration and starts a pending terminal.
    pub fn apply_terminal_config(&mut self) {
        self.app.ohos_apply_terminal_config();
        self.invalidate();
    }

    /// The latest completed offscreen frame.
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.app.frame.renderer.as_ref()?.snapshot()
    }

    /// Pointer/mouse movement, in physical pixels relative to the XComponent.
    pub fn pointer_move(&mut self, x_px: f32, y_px: f32) {
        if self.app.touch_blocks_mouse() {
            return;
        }
        let scale = self.density();
        self.app.notice_focus_from_input();
        self.app.on_mouse_move(x_px / scale, y_px / scale);
        self.app.settle_focus();
    }

    /// Primary/secondary/middle mouse button down. `button`: 0=left, 1=right, 2=middle.
    pub fn pointer_down(&mut self, button: i32) {
        if self.app.touch_blocks_mouse() {
            return;
        }
        self.app.notice_focus_from_input();
        self.app.on_mouse_down(mouse_button(button));
        self.app.settle_focus();
    }

    /// Mouse button up. `button`: 0=left, 1=right, 2=middle.
    pub fn pointer_up(&mut self, button: i32) {
        if self.app.touch_blocks_mouse() {
            return;
        }
        self.app.on_mouse_up(mouse_button(button));
        self.app.settle_focus();
    }

    /// Pointer left the surface.
    pub fn pointer_left(&mut self) {
        self.app.cursor_left();
    }

    /// A touch event in physical pixels relative to the XComponent.
    /// `phase`: 0=down, 1=up, 2=move, 3=cancel.
    pub fn touch(&mut self, phase: i32, id: u64, x_px: f32, y_px: f32) {
        let phase = match phase {
            0 => TouchPhase::Started,
            1 => TouchPhase::Ended,
            2 => TouchPhase::Moved,
            _ => TouchPhase::Cancelled,
        };
        let touch = Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: PhysicalPosition::new(f64::from(x_px), f64::from(y_px)),
            force: None,
            id,
        };
        self.app.notice_focus_from_input();
        self.app.on_touch(touch);
        self.app.settle_focus();
    }

    /// Wheel/trackpad scroll from an OHOS `AxisEvent`.
    ///
    /// `(dx, dy)` and `(x, y)` are in logical pixels (ArkTS vp). On OHOS mouse-wheel axis values
    /// are wheel angles in degrees, while touchpad two-finger scrolling reports displacement in
    /// logical pixels. `phase`: 0=begin, 1=end, 2=update, 3=cancel.
    pub fn axis_scroll(&mut self, dx: f32, dy: f32, x: f32, y: f32, phase: i32, mouse_wheel: bool) {
        if self.app.touch_blocks_mouse() {
            return;
        }
        let phase = match phase {
            0 => TouchPhase::Started,
            1 => TouchPhase::Ended,
            3 => TouchPhase::Cancelled,
            _ => TouchPhase::Moved,
        };
        if !mouse_wheel && phase == TouchPhase::Started {
            self.app.ohos_begin_scroll_gesture();
        }
        // BEGIN may carry zero delta; keep it to reset Winc's gesture direction lock. Other zero
        // delta events (notably END) carry no scroll information and may end a touchpad gesture.
        if dx == 0.0 && dy == 0.0 && phase != TouchPhase::Started {
            if !mouse_wheel && matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                self.app.ohos_finish_scroll_gesture();
            }
            return;
        }
        self.app.notice_focus_from_input();
        if self.app.pointer.mouse != (x, y) {
            self.app.on_mouse_move(x, y);
        }
        let delta = if mouse_wheel {
            // HarmonyOS reports mouse-wheel axis values in degrees (one standard detent is
            // 15 degrees) with the opposite sign to winit's LineDelta. Converting to LineDelta
            // also enables Winc's smooth wheel scrolling.
            MouseScrollDelta::LineDelta(-dx / 15.0, -dy / 15.0)
        } else {
            // Winit's PixelDelta is in physical pixels; Winc divides it by the renderer scale.
            // ArkTS axis values are in logical pixels (vp), so convert to physical pixels here.
            let scale = self.density();
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                f64::from(-dx * scale),
                f64::from(-dy * scale),
            ))
        };
        self.app.on_wheel_event(delta, phase);
        if !mouse_wheel && matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.app.ohos_finish_scroll_gesture();
        }
        self.app.settle_focus();
    }

    /// Current IME overlay state.
    pub fn ime_state(&self) -> OhosImeState {
        let active = self.app.takes_text()
            && self.app.ime.allowed.unwrap_or(true)
            && self.app.pending_chord.is_none();
        let rect = self
            .app
            .ime
            .cursor
            .unwrap_or(cpui_render::Rect::new(0.0, 0.0, 2.0, 18.0));
        OhosImeState {
            active,
            x: rect.x,
            y: rect.y,
            w: rect.w.max(2.0),
            h: rect.h.max(18.0),
        }
    }

    /// Temporary diagnostics for IME key routing.
    pub fn debug_ime(&self) -> String {
        format!(
            "composing={} ark={} focus={:?} preedit={:?} field={:?} allowed={:?}",
            self.composing(),
            self.ark_composing,
            self.app.focus,
            self.app.ime.preedit,
            self.app.ime.field_preedit,
            self.app.ime.allowed
        )
    }

    /// ArkTS-side IME composition state. Kept separately from the preedit text so keys
    /// cannot reach the editor or terminal if Winc's preedit was cleared while the IME
    /// still considers itself composing.
    pub fn set_ime_composing(&mut self, composing: bool) {
        self.ark_composing = composing;
    }

    /// IME composition text (preedit).
    pub fn ime_preedit(&mut self, text: String) {
        self.ark_composing = !text.is_empty();
        self.app.on_ime(Ime::Preedit(text, None));
        self.app.frame.dirty = true;
    }

    /// IME committed text; an empty string clears preedit.
    pub fn ime_commit(&mut self, text: String) {
        self.ark_composing = false;
        if text.is_empty() {
            self.app.on_ime(Ime::Preedit(String::new(), None));
        } else {
            self.app.on_ime(Ime::Commit(text));
        }
        self.app.frame.dirty = true;
    }

    /// Whether the IME is currently composing text in the editor, terminal or field.
    fn composing(&self) -> bool {
        self.ark_composing || self.app.ime_composing()
    }

    /// Surface visibility/focus changed.
    pub fn focus_changed(&mut self, focused: bool) {
        self.app.focus_changed(focused);
    }

    /// Persist the current session and editor state when the app goes to the background.
    pub fn save_on_background(&mut self) {
        self.app.vim_persist();
        self.app.save_session();
    }

    /// Translate one OHOS XComponent key event into Winc's input pipeline.
    /// `action`: 0=pressed, 1=released. `modifiers`: bit 0 Ctrl, bit 1 Shift, bit 2 Alt.
    pub fn key_event(&mut self, code: i32, action: i32, modifiers: u64) {
        let mut mods = ModifiersState::empty();
        mods.set(ModifiersState::CONTROL, modifiers & 1 != 0);
        mods.set(ModifiersState::SHIFT, modifiers & 2 != 0);
        mods.set(ModifiersState::ALT, modifiers & 4 != 0);
        self.app.modifiers_changed(mods);

        let down = action != 1;
        let repeat = if down {
            !self.pressed_keys.insert(code)
        } else {
            self.pressed_keys.remove(&code);
            false
        };
        let Some(key) = translate_ohos_key(code, mods) else {
            return;
        };

        // While the IME is composing, editing keys belong to the composition. The ArkTS host
        // normally leaves them to the input method (onKeyPreIme returns false); if one still
        // reaches Winc (for example through the XComponent key callback), ignore it instead of
        // editing the document or terminal under the preedit. Plain text keys are also owned
        // by the IME during composition; shortcuts with Ctrl/Alt remain available.
        if self.composing()
            && (is_composition_key(code)
                || (!mods.control_key() && !mods.alt_key() && key.text.is_some()))
        {
            return;
        }
        let state = if down {
            ElementState::Pressed
        } else {
            ElementState::Released
        };
        let text = if down && !mods.control_key() && !mods.alt_key() {
            key.text.clone()
        } else {
            None
        };
        let event = KeyEvent::synthetic(
            key.physical,
            key.logical.clone(),
            key.plain.clone(),
            text,
            key.location,
            state,
            repeat,
        );
        self.app.notice_focus_from_input();
        self.app.on_key(&event);
        self.app.settle_focus();
    }

    /// Returns the next queued system action for ArkTS, if any.
    pub fn take_system_action(&mut self) -> Option<OhosSystemAction> {
        PENDING_SYSTEM_ACTIONS.with(|queue| {
            let mut queue = queue.borrow_mut();
            (!queue.is_empty()).then(|| queue.remove(0))
        })
    }

    /// Returns the next queued file picker request for ArkTS, if any.
    pub fn take_pick_request(&mut self) -> Option<OhosPickRequest> {
        let kind = PENDING_PICKS.with(|queue| {
            let mut queue = queue.borrow_mut();
            (!queue.is_empty()).then(|| queue.remove(0))
        })?;
        let id = self.next_pick_id;
        self.next_pick_id = self.next_pick_id.wrapping_add(1);
        let (mode, name) = self.pick_description(&kind);
        let filters = self.pick_filters(&kind);
        self.pending_picks.insert(id, kind);
        Some(OhosPickRequest {
            id,
            mode,
            name,
            filters,
        })
    }

    /// Completes a picker request. `path` is `None` when the user cancelled or picking failed.
    /// `uri` is the original picker URI; its permission is persisted for future launches.
    pub fn picker_result(&mut self, id: u32, path: Option<PathBuf>, uri: &str) {
        let Some(kind) = self.pending_picks.remove(&id) else {
            return;
        };
        if path.is_some() && !uri.is_empty() {
            if let Some(store) = &self.uri_store {
                uri_store::persist_uri(store, uri);
            }
        }
        self.app.on_picked(kind, path);
        self.app.frame.dirty = true;
    }

    fn pick_description(&self, kind: &Pick) -> (String, String) {
        use Pick::*;
        match kind {
            OpenFolder
            | FolderOf(_)
            | WslFolder(_)
            | WorktreeFolder
            | AddFolder
            | Download(_)
            | PluginFolder
            | DevelopmentPluginFolder
            | PluginInputFolder { .. } => ("folder".to_owned(), String::new()),
            SaveAs(id) => ("save".to_owned(), self.app.save_name(*id)),
            SaveProject => ("save".to_owned(), "project.winc".to_owned()),
            ExportSettings => ("save".to_owned(), "winc-settings.json".to_owned()),
            PluginInputSaveFile { name, .. } => ("save".to_owned(), name.to_string()),
            _ => ("file".to_owned(), String::new()),
        }
    }

    fn pick_filters(&self, kind: &Pick) -> String {
        use Pick::*;
        let raw: Vec<String> = match kind {
            OpenProject => winc_config::PROJECT_EXTENSIONS
                .iter()
                .map(|ext| (*ext).to_owned())
                .collect(),
            ImportSettings | ImportTheme | ExportSettings => vec!["json".to_owned()],
            ImportKeymapFile => vec!["xml".to_owned(), "json".to_owned(), "jsonc".to_owned()],
            BackgroundImage => ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"]
                .iter()
                .map(|ext| (*ext).to_owned())
                .collect(),
            PluginInputFile { extensions, .. } | PluginInputSaveFile { extensions, .. } => {
                extensions.to_vec()
            }
            PluginArchive => vec!["zip".to_owned()],
            _ => Vec::new(),
        };
        raw.into_iter()
            .map(|ext| {
                let ext = ext.trim().trim_start_matches('.');
                format!(".{ext}")
            })
            .collect::<Vec<_>>()
            .join(",")
    }
}

fn mouse_button(button: i32) -> MouseButton {
    match button {
        1 => MouseButton::Right,
        2 => MouseButton::Middle,
        _ => MouseButton::Left,
    }
}

/// HarmonyOS key codes owned by an active IME composition.
///
/// Backspace and Delete edit the composing text, arrows and PageUp/PageDown/Home/End move
/// through candidates, Enter commits the candidate and Escape cancels the composition.
/// Tab is deliberately absent: leaving it to ArkUI would move focus away from the hidden
/// input instead of indenting in Winc.
fn is_composition_key(code: i32) -> bool {
    matches!(
        code,
        2055 | 2071 | 2070 | 2054 | 2119 | 2016 | 1 | 2068 | 2069 | 2081 | 2082
    ) || (2012..=2015).contains(&code)
}

struct OhosKey {
    physical: PhysicalKey,
    logical: Key,
    plain: Key,
    text: Option<String>,
    location: KeyLocation,
}

fn named_key(named: NamedKey, code: WinitKeyCode, location: KeyLocation) -> OhosKey {
    OhosKey {
        physical: PhysicalKey::Code(code),
        logical: Key::Named(named),
        plain: Key::Named(named),
        text: None,
        location,
    }
}

fn char_key(
    plain: char,
    shifted: char,
    code: WinitKeyCode,
    location: KeyLocation,
    shift: bool,
) -> OhosKey {
    let shown = if shift { shifted } else { plain };
    OhosKey {
        physical: PhysicalKey::Code(code),
        logical: Key::Character(shown.to_string().into()),
        plain: Key::Character(plain.to_string().into()),
        text: Some(shown.to_string()),
        location,
    }
}

fn translate_ohos_key(code: i32, mods: ModifiersState) -> Option<OhosKey> {
    use NamedKey as N;
    use WinitKeyCode as K;
    let shift = mods.shift_key();
    let loc = KeyLocation::Standard;

    // Letters: KEY_A..KEY_Z (2017..2042).
    if (2017..=2042).contains(&code) {
        const CODES: [K; 26] = [
            K::KeyA,
            K::KeyB,
            K::KeyC,
            K::KeyD,
            K::KeyE,
            K::KeyF,
            K::KeyG,
            K::KeyH,
            K::KeyI,
            K::KeyJ,
            K::KeyK,
            K::KeyL,
            K::KeyM,
            K::KeyN,
            K::KeyO,
            K::KeyP,
            K::KeyQ,
            K::KeyR,
            K::KeyS,
            K::KeyT,
            K::KeyU,
            K::KeyV,
            K::KeyW,
            K::KeyX,
            K::KeyY,
            K::KeyZ,
        ];
        let index = (code - 2017) as usize;
        let plain = (b'a' + index as u8) as char;
        let shifted = (b'A' + index as u8) as char;
        return Some(char_key(plain, shifted, CODES[index], loc, shift));
    }

    // Top-row digits: KEY_0..KEY_9 (2000..2009).
    if (2000..=2009).contains(&code) {
        const CODES: [K; 10] = [
            K::Digit0,
            K::Digit1,
            K::Digit2,
            K::Digit3,
            K::Digit4,
            K::Digit5,
            K::Digit6,
            K::Digit7,
            K::Digit8,
            K::Digit9,
        ];
        const SHIFTED: [char; 10] = [')', '!', '@', '#', '$', '%', '^', '&', '*', '('];
        let index = (code - 2000) as usize;
        let plain = (b'0' + index as u8) as char;
        return Some(char_key(plain, SHIFTED[index], CODES[index], loc, shift));
    }

    // Numpad digits: KEY_NUMPAD_0..9 (2103..2112).
    if (2103..=2112).contains(&code) {
        const CODES: [K; 10] = [
            K::Numpad0,
            K::Numpad1,
            K::Numpad2,
            K::Numpad3,
            K::Numpad4,
            K::Numpad5,
            K::Numpad6,
            K::Numpad7,
            K::Numpad8,
            K::Numpad9,
        ];
        let index = (code - 2103) as usize;
        let digit = (b'0' + index as u8) as char;
        return Some(char_key(
            digit,
            digit,
            CODES[index],
            KeyLocation::Numpad,
            false,
        ));
    }

    // Punctuation (US layout for shifted pairs).
    let punct = match code {
        2043 => Some((',', '<', K::Comma)),
        2044 => Some(('.', '>', K::Period)),
        2056 => Some(('`', '~', K::Backquote)),
        2057 => Some(('-', '_', K::Minus)),
        2058 => Some(('=', '+', K::Equal)),
        2059 => Some(('[', '{', K::BracketLeft)),
        2060 => Some((']', '}', K::BracketRight)),
        2061 => Some(('\\', '|', K::Backslash)),
        2062 => Some((';', ':', K::Semicolon)),
        2063 => Some(('\'', '"', K::Quote)),
        2064 => Some(('/', '?', K::Slash)),
        2065 => Some(('@', '@', K::Digit2)),
        2066 => Some(('+', '+', K::NumpadAdd)),
        2010 => Some(('*', '*', K::NumpadMultiply)),
        2011 => Some(('#', '#', K::Digit3)),
        2113 => Some(('/', '/', K::NumpadDivide)),
        2114 => Some(('*', '*', K::NumpadMultiply)),
        2115 => Some(('-', '-', K::NumpadSubtract)),
        2116 => Some(('+', '+', K::NumpadAdd)),
        2117 => Some(('.', '.', K::NumpadDecimal)),
        2118 => Some((',', ',', K::NumpadComma)),
        _ => None,
    };
    if let Some((plain, shifted, kc)) = punct {
        let location = if matches!(code, 2113..=2118 | 2010 | 2011 | 2065 | 2066) {
            if matches!(code, 2113..=2118) {
                KeyLocation::Numpad
            } else {
                loc
            }
        } else {
            loc
        };
        return Some(char_key(plain, shifted, kc, location, shift));
    }

    let key = match code {
        2049 => named_key(N::Tab, K::Tab, loc),
        2050 => {
            let mut key = named_key(N::Space, K::Space, loc);
            key.text = Some(" ".to_owned());
            key
        }
        2054 => named_key(N::Enter, K::Enter, loc),
        2119 => named_key(N::Enter, K::NumpadEnter, KeyLocation::Numpad),
        2055 => named_key(N::Backspace, K::Backspace, loc),
        2071 => named_key(N::Delete, K::Delete, loc),
        2070 => named_key(N::Escape, K::Escape, loc),
        2012 => named_key(N::ArrowUp, K::ArrowUp, loc),
        2013 => named_key(N::ArrowDown, K::ArrowDown, loc),
        2014 => named_key(N::ArrowLeft, K::ArrowLeft, loc),
        2015 => named_key(N::ArrowRight, K::ArrowRight, loc),
        2016 => named_key(N::Enter, K::Enter, loc),
        1 | 2081 => named_key(N::Home, K::Home, loc),
        2082 => named_key(N::End, K::End, loc),
        2068 => named_key(N::PageUp, K::PageUp, loc),
        2069 => named_key(N::PageDown, K::PageDown, loc),
        2083 => named_key(N::Insert, K::Insert, loc),
        2045 => named_key(N::Alt, K::AltLeft, KeyLocation::Left),
        2046 => named_key(N::Alt, K::AltRight, KeyLocation::Right),
        2047 => named_key(N::Shift, K::ShiftLeft, KeyLocation::Left),
        2048 => named_key(N::Shift, K::ShiftRight, KeyLocation::Right),
        2072 => named_key(N::Control, K::ControlLeft, KeyLocation::Left),
        2073 => named_key(N::Control, K::ControlRight, KeyLocation::Right),
        2076 => named_key(N::Super, K::SuperLeft, KeyLocation::Left),
        2077 => named_key(N::Super, K::SuperRight, KeyLocation::Right),
        2090 => named_key(N::F1, K::F1, loc),
        2091 => named_key(N::F2, K::F2, loc),
        2092 => named_key(N::F3, K::F3, loc),
        2093 => named_key(N::F4, K::F4, loc),
        2094 => named_key(N::F5, K::F5, loc),
        2095 => named_key(N::F6, K::F6, loc),
        2096 => named_key(N::F7, K::F7, loc),
        2097 => named_key(N::F8, K::F8, loc),
        2098 => named_key(N::F9, K::F9, loc),
        2099 => named_key(N::F10, K::F10, loc),
        2100 => named_key(N::F11, K::F11, loc),
        2101 => named_key(N::F12, K::F12, loc),
        _ => {
            return Some(OhosKey {
                physical: PhysicalKey::Unidentified(NativeKeyCode::Unidentified),
                logical: Key::Unidentified(NativeKey::Unidentified),
                plain: Key::Unidentified(NativeKey::Unidentified),
                text: None,
                location: loc,
            });
        }
    };
    Some(key)
}
