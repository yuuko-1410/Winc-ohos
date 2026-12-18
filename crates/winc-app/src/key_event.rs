//! Platform-neutral key event used by Winc's input handling.
//!
//! Winit does not expose a public constructor for `winit::event::KeyEvent` on HarmonyOS, so
//! Winc's handlers take this local type. Desktop events are converted at the winit boundary;
//! OHOS synthesizes them directly from XComponent key callbacks.

use winit::event::ElementState;
use winit::keyboard::{Key, KeyLocation, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct KeyEvent {
    /// Physical key position.
    pub physical_key: PhysicalKey,
    /// Logical key with modifiers applied.
    pub logical_key: Key,
    /// Text produced by the key press, if any.
    pub text: Option<String>,
    /// Key location (standard, left/right modifier, numpad).
    pub location: KeyLocation,
    /// Pressed or released.
    pub state: ElementState,
    /// Auto-repeat while held.
    pub repeat: bool,
    /// Key without modifiers, for shortcut matching.
    plain_key: Key,
    /// Text with all modifiers, for platforms that need it.
    all_text: Option<String>,
}

impl KeyEvent {
    /// Converts a winit key event at the platform event boundary.
    pub fn from_winit(event: &winit::event::KeyEvent) -> Self {
        Self {
            physical_key: event.physical_key,
            logical_key: event.logical_key.clone(),
            text: event.text.as_ref().map(ToString::to_string),
            location: event.location,
            state: event.state,
            repeat: event.repeat,
            plain_key: event.key_without_modifiers(),
            all_text: event.text_with_all_modifiers().map(str::to_owned),
        }
    }

    /// Builds an event synthesized by a platform host.
    #[allow(clippy::too_many_arguments)]
    pub fn synthetic(
        physical_key: PhysicalKey,
        logical_key: Key,
        plain_key: Key,
        text: Option<String>,
        location: KeyLocation,
        state: ElementState,
        repeat: bool,
    ) -> Self {
        Self {
            physical_key,
            logical_key,
            text: text.clone(),
            location,
            state,
            repeat,
            plain_key,
            all_text: text,
        }
    }

    /// The key without modifiers, ignoring layout.
    pub fn key_without_modifiers(&self) -> Key {
        self.plain_key.clone()
    }

    /// Text with all modifiers applied.
    pub fn text_with_all_modifiers(&self) -> Option<&str> {
        self.all_text.as_deref()
    }
}
