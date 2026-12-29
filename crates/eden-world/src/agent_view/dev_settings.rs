//! Eden's dev settings (`eden-dev.txt`).

/// Eden's dev settings: Eden-made,
/// local, never derived from the server and never sent. Held by the map
/// view. The switches are `eden-dev.txt`'s lines, the windows are the main
/// window's buttons, the free camera is Ctrl+Shift+F.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "a menu of independent check boxes, one field each"
)]
pub struct DevSettings {
    /// "Freeze world": every world clock stops (offline viewer only, the
    /// map view ignores it with a session). Starts from [`FREEZE_ENV`];
    /// never persisted.
    pub freeze: bool,
    /// "Camera smoothing": the follow camera's eases (Eden-only; on =
    /// retail).
    pub smoothing: bool,
    /// "Demo NPCs": the synthetic set's own agents drawn (the demo scene's
    /// models and walkers; the home player and stood agents always are).
    /// Off despawns them through the drawn set's sync, on spawns them back.
    pub demo_npcs: bool,
    /// "Props": the map's prop parts drawn (`PropClock::show_props`; the
    /// foliage is its own).
    pub props: bool,
    /// "Party select takes control": selecting a stood agent (a party
    /// member) makes it the controlled one ([`super::selection::select`]).
    pub party_control: bool,
    /// "Explorer view" (OURS; a session only): the view
    /// detached from the character ([`super::api::set_detached`]). Never persisted; a
    /// server map change clears it (`MapView::load_session_map`).
    pub explorer_view: bool,
}

impl Default for DevSettings {
    fn default() -> Self {
        Self {
            freeze: std::env::var_os(FREEZE_ENV).is_some_and(|v| v == "1"),
            smoothing: true,
            demo_npcs: true,
            props: true,
            party_control: true,
            explorer_view: false,
        }
    }
}

/// The dev settings file in Eden's local data directory
/// (`eden_base::profile`).
const DEV_SETTINGS_FILE: &str = "eden-dev.txt";
/// The file's first line.
const DEV_SETTINGS_HEADER: &str = "eden-dev 1";
/// The smoothing line's key; its value is `1` (on) or `0` (off).
const DEV_SMOOTHING_KEY: &str = "smoothing";
/// The "Demo NPCs" line's key, `1` or `0`.
const DEV_DEMO_NPCS_KEY: &str = "demo-npcs";
/// The "Props" line's key, `1` or `0`.
const DEV_PROPS_KEY: &str = "props";
/// The "Party select takes control" line's key, `1` or `0`.
const DEV_PARTY_CONTROL_KEY: &str = "party-control";

impl DevSettings {
    /// The settings at start: the file's switches (kept
    /// with the other local settings; edited by hand). No file, or one that
    /// will not decode (reported): the defaults.
    pub fn load() -> Self {
        let Some(path) = eden_base::profile::data_file(DEV_SETTINGS_FILE) else {
            return Self::default();
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::decode(&text).unwrap_or_else(|why| {
                eden_base::report(&format_args!("{}: {why}; the defaults", path.display()));
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    /// The file's settings over the defaults: the header first; unknown keys
    /// are skipped (a later Eden's); a known key with a bad value refuses
    /// the file.
    fn decode(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        if lines.next().map(str::trim) != Some(DEV_SETTINGS_HEADER) {
            return Err(format!("not an `{DEV_SETTINGS_HEADER}` file"));
        }
        let mut menu = Self::default();
        for line in lines.map(str::trim).filter(|l| !l.is_empty()) {
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            let switch = match key {
                DEV_SMOOTHING_KEY => &mut menu.smoothing,
                DEV_DEMO_NPCS_KEY => &mut menu.demo_npcs,
                DEV_PROPS_KEY => &mut menu.props,
                DEV_PARTY_CONTROL_KEY => &mut menu.party_control,
                _ => continue,
            };
            *switch = match value.trim() {
                "1" => true,
                "0" => false,
                other => return Err(format!("{key} {other:?}")),
            };
        }
        Ok(menu)
    }
}

/// `EDEN_FREEZE=1`: the offline window opens with the world frozen.
const FREEZE_ENV: &str = "EDEN_FREEZE";

#[cfg(test)]
mod tests {
    /// The dev settings file: the smoothing switch round-trips; a wrong
    /// header or a bad value refuses the file (the defaults then stand);
    /// unknown keys are a later Eden's and are skipped.
    #[test]
    fn the_dev_settings_file_keeps_the_smoothing_switch() {
        use super::DevSettings;
        let off = DevSettings {
            smoothing: false,
            ..DevSettings::default()
        };
        assert_eq!(DevSettings::decode("eden-dev 1\nsmoothing 0\n"), Ok(off));
        assert!(DevSettings::default().smoothing, "on = retail by default");
        assert!(DevSettings::decode("eden-keybinds 1\nsmoothing 0\n").is_err());
        assert!(DevSettings::decode("eden-dev 1\nsmoothing maybe\n").is_err());
        let later = DevSettings::decode("eden-dev 1\nfuture 7\nsmoothing 0\n");
        assert_eq!(later, Ok(off));
    }
}
