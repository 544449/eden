//! Ctrl+Shift+H in every Eden window: the client's
//! interface toggle, and Eden's own egui panels with it.
//!
//! The client's root flips its hidden-UI flag and shows or hides the UI: every UI
//! frame goes (windows, tooltips, name tags, the caption buttons), the scene
//! stays, the cursor stays, nothing is sent. Eden does that to its game layer
//! (`Tree::set_interface_hidden`) and **also hides every egui panel**, so
//! only the 3D scene is
//! left. Uploads, ticks and the session go on underneath.
//!
//! | Window | Hidden |
//! |---|---|
//! | the game screens (`ui_demo`, the pregame) | the UI frames and the caption buttons; the pregame scene stays; the F6 probe |
//! | the map viewer, in a session or not (`map_view`) | the world's game layer; the map list, the replay legs, the load bar, the triage button and status, the egui caption buttons |
//! | the egui pregame (`pregame`) | every panel (the grid, the buttons, the explorer) and the caption buttons |
//!
//! **The chord is the binds'** (`KeyBinds::hide_ui`): the client's H with
//! exactly Ctrl+Shift, unless Eden's local file moves it (OURS). Its key is
//! taken **ahead of a focused game control** (typing in the chat does not stop
//! it, as in the client) and egui's, **never while a modal frame is up**, and
//! an auto-repeat is nobody's. The OS modifier state counts either Control key
//! (OURS, as Ctrl+Shift+F's; the client's meta counts the left one).
//! Ctrl+Shift+F9 triage still works hidden, and says so.
//!
//! Eden-original glue; the rule is the client's.

use eden_client::keybinds::{HIDE_UI, HideUiKey, HotKey, KeyBindsFile, root_keys};

/// The meta state egui's modifiers stand for.
pub(crate) const fn meta(modifiers: egui::Modifiers) -> u8 {
    root_keys::meta_of(modifiers.alt, modifiers.ctrl, modifiers.shift)
}

/// What a key event (by its key code) does to the toggle.
pub(crate) const fn key(
    chord: HotKey,
    ui_key: u8,
    modifiers: egui::Modifiers,
    pressed: bool,
    repeat: bool,
    modal: bool,
) -> Option<HideUiKey> {
    root_keys::hide_ui_key(chord, ui_key, meta(modifiers), pressed, repeat, modal)
}

/// Takes the chord's presses and repeats out of `input`'s key events (keys
/// egui got): whether the flag flips (an odd number of first presses).
/// Releases stay; nothing registered the key's release.
pub(crate) fn take(input: &mut egui::RawInput, chord: HotKey, modal: bool) -> bool {
    let mut flips = false;
    input.events.retain(|event| {
        let egui::Event::Key {
            key: egui_key,
            physical_key,
            pressed,
            repeat,
            modifiers,
        } = *event
        else {
            return true;
        };
        let ui_key = eden_platform::keys::ui_key_from_egui(physical_key.unwrap_or(egui_key));
        match key(chord, ui_key, modifiers, pressed, repeat, modal) {
            Some(HideUiKey::Toggle) => {
                flips = !flips;
                false
            }
            Some(HideUiKey::Dropped) => false,
            None => true,
        }
    });
    flips
}

/// The chord for a window that holds no binds (the game screens, the egui
/// pregame): Eden's local file's, else the client's. A file that will not
/// decode leaves the client's (the binds' loader reports it).
pub(crate) fn chord() -> HotKey {
    crate::agent_view::input::keybinds_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| KeyBindsFile::decode(&text).ok())
        .and_then(|file| file.hide_ui)
        .unwrap_or(HIDE_UI)
}

#[cfg(test)]
pub(crate) mod tests {
    use eden_client::keybinds::HIDE_UI;

    /// A key event as egui-winit sends it.
    pub(crate) fn key_event(
        key: egui::Key,
        modifiers: egui::Modifiers,
        pressed: bool,
        repeat: bool,
    ) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat,
            modifiers,
        }
    }

    pub(crate) const CTRL_SHIFT: egui::Modifiers = egui::Modifiers {
        ctrl: true,
        shift: true,
        ..egui::Modifiers::NONE
    };

    /// egui's keys: a first Ctrl+Shift+H press flips and is taken, a repeat
    /// is taken without a flip, a release, a bare H and Ctrl+Alt+Shift+H
    /// stay; two presses flip back; a modal frame keeps them all.
    ///
    /// Fails when `take` keeps the chord's events (the game layer would type it
    /// too).
    #[test]
    fn the_chord_is_taken_from_egui_and_flips_per_first_press() {
        let alt_ctrl_shift = egui::Modifiers {
            alt: true,
            ..CTRL_SHIFT
        };
        let events = vec![
            key_event(egui::Key::H, CTRL_SHIFT, true, false),
            key_event(egui::Key::H, CTRL_SHIFT, true, true),
            key_event(egui::Key::H, CTRL_SHIFT, false, false),
            key_event(egui::Key::H, egui::Modifiers::NONE, true, false),
            key_event(egui::Key::H, alt_ctrl_shift, true, false),
        ];
        let mut input = egui::RawInput {
            events: events.clone(),
            ..egui::RawInput::default()
        };
        assert!(super::take(&mut input, HIDE_UI, false), "one press flips");
        assert_eq!(input.events, events[2..].to_vec(), "press and repeat taken");

        let mut twice = egui::RawInput {
            events: vec![events[0].clone(), events[0].clone()],
            ..egui::RawInput::default()
        };
        assert!(!super::take(&mut twice, HIDE_UI, false), "two flip back");
        assert_eq!(twice.events, []);

        let mut modal = egui::RawInput {
            events: events.clone(),
            ..egui::RawInput::default()
        };
        assert!(!super::take(&mut modal, HIDE_UI, true));
        assert_eq!(modal.events, events, "the dialog's");
    }
}
