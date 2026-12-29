//! GWToolbox's "Snap to Frame" and "Snap
//! Offset" (`ToolboxUIElement.cpp` 378-420, `DrawSizeAndPositionSettings`,
//! upstream `d67747b9b`): the client frame an element follows
//! (`snapped_frame_label`, none or one of `available_frame_labels`) and its
//! offset from that frame's top-left (`snap_offset`, device px).
//!
//! The toolbox windows keep theirs in their layout settings
//! ([`super::toolbox_window::SNAP_FRAME`] ..); the widgets' are
//! [`PrefId::WidgetSnap`]`(widget, field)`, held only in the model: their
//! store is the widget layout file's snap record,
//! which the HUD mirrors into them and writes back from them.
//!
//! A widget's "Position" / "Size" drags and "Lock Position" / "Lock Size"
//! boxes (413-458) are its further fields, held the same way: the place is
//! the layout file's place record, the locks its lock record.
//!
//! Source: transcribed from GWToolbox++ `ToolboxUIElement.cpp`
//! (`upstream/dev` `d67747b9b`).

use super::{EdenPref, PrefId};

/// The frame: 0 none, `n` the `n`-th of `eden_ui::game::widget_place::SNAP_FRAMES`.
pub const FRAME: u8 = 0;
/// `snap_offset[0]`, device px, stored [`BIAS`]ed.
pub const X: u8 = 1;
/// `snap_offset[1]`, device px, stored [`BIAS`]ed.
pub const Y: u8 = 2;
/// The "Position" drag's first number (`ToolboxUIElement.cpp` 413), device
/// px: the widget's own place, mirrored from the layout file (0 until shown).
pub const POS_X: u8 = 3;
/// Its second number.
pub const POS_Y: u8 = 4;
/// The "Size" drag's first number (431), device px (resizable widgets).
pub const SIZE_W: u8 = 5;
/// Its second number.
pub const SIZE_H: u8 = 6;
/// "Lock Position" (`lock_move`, 452): on by default for a widget
/// (`ToolboxWidget.h` 7); "Unlock Move All" overrides it.
pub const LOCK_MOVE: u8 = 7;
/// "Lock Size" (`lock_size`, 456), as [`LOCK_MOVE`].
pub const LOCK_SIZE: u8 = 8;
/// The field count.
pub const FIELDS: u8 = 9;
/// The frame choices past none (`available_frame_labels`, 9).
pub const FRAMES: u32 = 9;
/// An offset's stored zero (**OURS**: the model's values are unsigned).
pub const BIAS: u32 = 4096;
/// An offset's stored top: ±[`BIAS`] px (**OURS**: GWToolbox's drag has no
/// limit).
pub const OFFSET_MAX: u32 = 2 * BIAS;
/// [`BIAS`] and [`OFFSET_MAX`] as px (the test keeps them equal).
const BIAS_PX: i32 = 4096;
const MAX_PX: i32 = 8192;

/// The widgets with the two rows, by their "Show breakout button" switch
/// (the switch their Options rows sit under). Append only.
pub const WIDGETS: [EdenPref; 10] = [
    EdenPref::BreakoutHealth,
    EdenPref::BreakoutDistance,
    EdenPref::BreakoutCorpses,
    EdenPref::BreakoutServerInfo,
    EdenPref::BreakoutTimer,
    EdenPref::BreakoutLatency,
    EdenPref::BreakoutVanquish,
    EdenPref::BreakoutFavor,
    EdenPref::BreakoutTitleTracker,
    EdenPref::BreakoutAlcohol,
];

/// By [`WIDGETS`] index: whether the widget has the "Size" drag and "Lock
/// Size" (`is_resizable`; the Health and Distance widgets set it false,
/// `HealthWidget.h` / `DistanceWidget.h`).
pub const RESIZABLE: [bool; 10] = [false, false, true, true, true, true, true, true, true, true];

/// The widget whose "Show breakout button" switch is `shown`.
#[must_use]
pub fn widget_of(shown: EdenPref) -> Option<u8> {
    WIDGETS
        .iter()
        .position(|&p| p == shown)
        .and_then(|i| u8::try_from(i).ok())
}

/// Whether `(widget, field)` names a setting.
#[must_use]
pub const fn valid(widget: u8, field: u8) -> bool {
    (widget as usize) < WIDGETS.len() && field < FIELDS
}

/// `field`'s default: no frame, no offset, no place yet, locked.
#[must_use]
pub const fn default(field: u8) -> u32 {
    match field {
        X | Y => BIAS,
        LOCK_MOVE | LOCK_SIZE => 1,
        _ => 0,
    }
}

/// `value` brought into `field`'s domain.
#[must_use]
pub const fn clamp(field: u8, value: u32) -> u32 {
    let top = match field {
        FRAME => FRAMES,
        X | Y => OFFSET_MAX,
        POS_X | POS_Y => super::toolbox_window::PLACE_MAX_PX,
        SIZE_W | SIZE_H => super::toolbox_window::SIZE_MAX_PX,
        _ => 1,
    };
    if value > top { top } else { value }
}

/// A stored offset as px.
#[must_use]
pub fn offset_of(stored: u32) -> i32 {
    i32::try_from(stored.min(OFFSET_MAX))
        .unwrap_or(0)
        .saturating_sub(BIAS_PX)
}

/// `px` as a stored offset (clamped to the range).
#[must_use]
pub fn stored_of(px: i32) -> u32 {
    u32::try_from(px.saturating_add(BIAS_PX).clamp(0, MAX_PX)).unwrap_or(BIAS)
}

/// The setting `(widget, field)`.
#[must_use]
pub const fn pref(widget: u8, field: u8) -> PrefId {
    PrefId::WidgetSnap(widget, field)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Catches an offset that does not survive the store (signed px both ways,
    /// clamped at the ends) or a default that snaps.
    #[test]
    fn snap_offsets_round_trip_through_the_store() {
        for px in [-4096, -37, 0, 12, 4096] {
            assert_eq!(offset_of(stored_of(px)), px);
        }
        assert_eq!(stored_of(9000), OFFSET_MAX);
        assert_eq!(stored_of(-9000), 0);
        assert_eq!(default(FRAME), 0);
        assert_eq!(offset_of(default(X)), 0);
        assert_eq!(clamp(FRAME, 40), FRAMES);
        assert_eq!(widget_of(EdenPref::BreakoutTimer), Some(4));
        assert!(!valid(10, FRAME) && !valid(0, FIELDS));
        assert_eq!(
            (default(LOCK_MOVE), default(LOCK_SIZE)),
            (1, 1),
            "widgets start locked"
        );
        assert_eq!((default(POS_X), clamp(LOCK_MOVE, 7)), (0, 1));
        assert_eq!(
            clamp(SIZE_W, 99_999),
            super::super::toolbox_window::SIZE_MAX_PX
        );
        assert_eq!(u32::try_from(BIAS_PX), Ok(BIAS));
        assert_eq!(u32::try_from(MAX_PX), Ok(OFFSET_MAX));
    }

    /// Catches a widget's snap setting written to the prefs file (its store is
    /// the widget layout file) or not held by the model.
    #[test]
    fn widget_snap_settings_stay_out_of_the_prefs_file() {
        use super::super::OptionsPrefs;
        let mut prefs = OptionsPrefs::new();
        assert_eq!(prefs.get(pref(4, X)), BIAS, "the default");
        assert!(prefs.set(pref(4, FRAME), 3));
        assert!(!prefs.set(pref(10, FRAME), 3), "no such widget");
        assert_eq!(prefs.get(pref(4, FRAME)), 3);
        let text = prefs.merge_into("");
        assert!(!text.contains("Snap"), "{text}");
    }
}
