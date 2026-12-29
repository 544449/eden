//! GWToolbox's per-window layout settings
//! (`ToolboxUIElement.cpp` 141-146 fields, 463-498 rows, `d67747b9b`): "Show
//! titlebar", "Show close button", "Auto Size", "Auto-resize on
//! collapse/expand" and its "Collapsed size" / "Expanded size", one set per
//! toolbox window ([`PrefId::ToolboxWindow`]`(slot, field)`; the slots are
//! `eden_ui::game::toolbox::WINDOWS`).
//!
//! Stored as the model's other set prefs and written to the prefs file as
//! `EdenToolboxWindow_<slot>_<field> <value>` lines ([`key_of`]). The sizes are
//! device px, 0 = keep the current size (GWToolbox's own rule).
//!
//! Source: transcribed from GWToolbox++ `ToolboxUIElement.cpp`
//! (`upstream/dev` `d67747b9b`).

use super::PrefId;

/// The prefs file's key: one key per
/// setting, `EdenToolboxWindow_<slot>_<field> <value>` ([`key_of`]); the
/// first form, `EdenToolboxWindow <slot> <field> <value>` ([`parse`]), is
/// still read (`setup::settings` kept one value per key, so only its last
/// line survived `eden.toml`).
pub const KEY: &str = "EdenToolboxWindow";

/// Setting `(slot, field)`'s key.
#[must_use]
pub fn key_of(slot: u8, field: u8) -> String {
    format!("{KEY}_{slot}_{field}")
}

/// The `(slot, field)` a [`key_of`] key names, `None` for any other key.
#[must_use]
pub fn parse_key(key: &str) -> Option<PrefId> {
    let rest = key.strip_prefix(KEY)?.strip_prefix('_')?;
    let (slot, field) = rest.split_once('_')?;
    let (slot, field) = (slot.parse::<u8>().ok()?, field.parse::<u8>().ok()?);
    valid(slot, field).then_some(PrefId::ToolboxWindow(slot, field))
}
/// The slots a window may take (`eden_ui::game::toolbox::WINDOWS` fits).
pub const SLOTS: u8 = 64;

/// `show_titlebar` (default on).
pub const TITLEBAR: u8 = 0;
/// `show_closebutton` (default on).
pub const CLOSE: u8 = 1;
/// `auto_size` (default off).
pub const AUTO_SIZE: u8 = 2;
/// `auto_resize_on_collapse` (default off).
pub const COLLAPSE_RESIZE: u8 = 3;
/// `collapsed_size[0]`, px.
pub const COLLAPSED_W: u8 = 4;
/// `collapsed_size[1]`, px.
pub const COLLAPSED_H: u8 = 5;
/// `expanded_size[0]`, px.
pub const EXPANDED_W: u8 = 6;
/// `expanded_size[1]`, px.
pub const EXPANDED_H: u8 = 7;
/// `lock_move` (default off,
/// `ToolboxUIElement.cpp` 452 "Lock Position").
pub const LOCK_MOVE: u8 = 8;
/// `lock_size` (default off, 456 "Lock Size").
pub const LOCK_SIZE: u8 = 9;
/// The "Position" drag's first number (`window->Pos.x`, 413), px: the
/// window's own place, written back each frame (0 until it opened).
pub const POS_X: u8 = 10;
/// Its second number (`window->Pos.y`), px.
pub const POS_Y: u8 = 11;
/// The "Size" drag's first number (`window->SizeFull.x`, 431), px.
pub const SIZE_W: u8 = 12;
/// Its second number (`window->SizeFull.y`), px.
pub const SIZE_H: u8 = 13;
/// `snapped_frame_label` ("Snap to Frame",
/// `ToolboxUIElement.cpp` 378): 0 none, else the frame's number
/// ([`super::widget_snap::FRAME`]).
pub const SNAP_FRAME: u8 = 14;
/// `snap_offset[0]` ("Snap Offset", 408), device px, stored biased
/// ([`super::widget_snap::BIAS`]).
pub const SNAP_X: u8 = 15;
/// `snap_offset[1]`, device px, stored biased.
pub const SNAP_Y: u8 = 16;
/// The field count.
pub const FIELDS: u8 = 17;
/// A size field's top, px (**OURS**: GWToolbox's drag has none).
pub const SIZE_MAX_PX: u32 = 4096;
/// A place field's top, px (**OURS**: a client window may be wider than
/// [`SIZE_MAX_PX`], two 8K screens side by side are 15,360).
pub const PLACE_MAX_PX: u32 = 16_384;

/// `field`'s default, `None` past the fields.
#[must_use]
pub const fn default(field: u8) -> Option<u32> {
    match field {
        TITLEBAR | CLOSE => Some(1),
        AUTO_SIZE..=SIZE_H | SNAP_FRAME => Some(0),
        SNAP_X | SNAP_Y => Some(super::widget_snap::BIAS),
        _ => None,
    }
}

/// Whether `(slot, field)` names a setting.
#[must_use]
pub const fn valid(slot: u8, field: u8) -> bool {
    slot < SLOTS && field < FIELDS
}

/// `value` brought into `field`'s domain.
#[must_use]
pub const fn clamp(field: u8, value: u32) -> u32 {
    if field >= SNAP_FRAME {
        super::widget_snap::clamp(field.saturating_sub(SNAP_FRAME), value)
    } else if field < COLLAPSED_W || field == LOCK_MOVE || field == LOCK_SIZE {
        if value == 0 { 0 } else { 1 }
    } else {
        let top = if field == POS_X || field == POS_Y {
            PLACE_MAX_PX
        } else {
            SIZE_MAX_PX
        };
        if value > top { top } else { value }
    }
}

/// One `<slot> <field> <value>` line body, `None` when it will not parse or
/// names no setting.
#[must_use]
pub fn parse(raw: &str) -> Option<(PrefId, u32)> {
    let mut parts = raw.split_whitespace();
    let slot = parts.next()?.parse::<u8>().ok()?;
    let field = parts.next()?.parse::<u8>().ok()?;
    let value = parts.next()?.parse::<u32>().ok()?;
    (valid(slot, field) && parts.next().is_none())
        .then(|| (PrefId::ToolboxWindow(slot, field), clamp(field, value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Catches the line form or the defaults drifting from GWToolbox's
    /// (`show_titlebar` / `show_closebutton` on, the rest off).
    #[test]
    fn toolbox_window_lines_parse_and_default_as_gwtoolbox() {
        assert_eq!(default(TITLEBAR), Some(1));
        assert_eq!(default(CLOSE), Some(1));
        assert_eq!(default(AUTO_SIZE), Some(0));
        assert_eq!(default(EXPANDED_H), Some(0));
        assert_eq!(default(FIELDS), None);
        assert_eq!(parse("3 1 0"), Some((PrefId::ToolboxWindow(3, CLOSE), 0)));
        assert_eq!(
            parse("2 4 9000"),
            Some((PrefId::ToolboxWindow(2, COLLAPSED_W), SIZE_MAX_PX))
        );
        assert_eq!(
            parse("2 2 7"),
            Some((PrefId::ToolboxWindow(2, AUTO_SIZE), 1))
        );
        assert_eq!(
            parse("2 8 3"),
            Some((PrefId::ToolboxWindow(2, LOCK_MOVE), 1))
        );
        assert_eq!(
            parse("2 10 300"),
            Some((PrefId::ToolboxWindow(2, POS_X), 300))
        );
        assert_eq!(
            parse("2 14 40"),
            Some((PrefId::ToolboxWindow(2, SNAP_FRAME), 9)),
            "the snap-to-frame field: the frame's number, clamped"
        );
        assert_eq!(default(SNAP_X), Some(super::super::widget_snap::BIAS));
        assert_eq!(parse("2 17 1"), None, "no such field");
        assert_eq!(parse("64 0 1"), None, "no such slot");
        assert_eq!(parse("2 0"), None, "truncated");
        assert_eq!(parse("2 0 1 1"), None, "trailing");
    }

    /// A window or widget placed past x = 4096 (a client window wider than
    /// that) keeps its place, not clamped to 4096 and snapped back every
    /// frame. Sizes keep their own top.
    #[test]
    fn a_place_past_4096_px_is_kept() {
        use super::super::widget_snap;
        assert_eq!(clamp(POS_X, 5000), 5000);
        assert_eq!(clamp(POS_Y, 99_999), PLACE_MAX_PX);
        assert_eq!(clamp(SIZE_W, 5000), SIZE_MAX_PX);
        assert_eq!(widget_snap::clamp(widget_snap::POS_X, 5000), 5000);
        assert_eq!(widget_snap::clamp(widget_snap::SIZE_W, 5000), SIZE_MAX_PX);
    }

    /// Catches a setting not surviving the prefs file, or an unset one not
    /// reading its default.
    #[test]
    fn toolbox_window_settings_survive_the_prefs_file() {
        use super::super::OptionsPrefs;
        let mut prefs = OptionsPrefs::new();
        assert_eq!(prefs.get(PrefId::ToolboxWindow(5, TITLEBAR)), 1);
        assert!(prefs.set(PrefId::ToolboxWindow(5, TITLEBAR), 0));
        assert!(
            !prefs.set(PrefId::ToolboxWindow(5, TITLEBAR), 0),
            "unchanged"
        );
        assert!(prefs.set(PrefId::ToolboxWindow(5, EXPANDED_W), 320));
        assert!(!prefs.set(PrefId::ToolboxWindow(SLOTS, TITLEBAR), 0));
        let text = prefs.merge_into("");
        assert!(text.contains("EdenToolboxWindow_5_0 0\n"), "{text}");
        let (back, notes) = OptionsPrefs::decode(&text);
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(back.get(PrefId::ToolboxWindow(5, TITLEBAR)), 0);
        assert_eq!(back.get(PrefId::ToolboxWindow(5, EXPANDED_W)), 320);
        assert_eq!(back.get(PrefId::ToolboxWindow(5, CLOSE)), 1);
        // Written once: the old line is replaced, not kept beside the new.
        assert_eq!(back.merge_into(&text).matches(KEY).count(), 2);
        // The first form (one key for all) is still read, and rewritten.
        let old = format!("{}\nEdenToolboxWindow 7 1 0\n", super::super::HEADER);
        let (read, _) = OptionsPrefs::decode(&old);
        assert_eq!(read.get(PrefId::ToolboxWindow(7, CLOSE)), 0);
        let new = read.merge_into(&old);
        assert!(!new.contains("EdenToolboxWindow 7"), "{new}");
        assert!(new.contains("EdenToolboxWindow_7_1 0\n"), "{new}");
    }

    /// Catches all but the last window setting lost on the way through
    /// `eden.toml` (`Settings::set_prefs_text` keeps one value per key).
    #[test]
    fn toolbox_window_settings_survive_eden_toml() {
        use super::super::OptionsPrefs;
        use crate::setup::settings::Settings;
        let mut prefs = OptionsPrefs::new();
        let set = [
            (2, TITLEBAR, 0),
            (2, EXPANDED_W, 640),
            (9, CLOSE, 0),
            (9, AUTO_SIZE, 1),
        ];
        for (slot, field, v) in set {
            assert!(prefs.set(PrefId::ToolboxWindow(slot, field), v));
        }
        let mut settings = Settings::new();
        settings.set_prefs_text(&prefs.merge_into(""));
        let reread = Settings::parse(&settings.to_text()).expect("eden.toml");
        let (back, notes) = OptionsPrefs::decode(&reread.prefs_text());
        assert!(notes.is_empty(), "{notes:?}");
        for (slot, field, v) in set {
            assert_eq!(
                back.get(PrefId::ToolboxWindow(slot, field)),
                v,
                "{slot}/{field}"
            );
        }
    }
}
