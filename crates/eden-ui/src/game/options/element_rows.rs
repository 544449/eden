//! The rows of one element: a toolbox window, a widget or a breakout button.

use super::pages::{Row, Text};
use super::{
    BREAKOUT_BOX, BREAKOUT_SLIDER, SNAP_DROP, SNAP_SLIDER, TOOLBOX_WINDOW_BOX,
    TOOLBOX_WINDOW_SLIDER, WIDGET_LAYOUT_BOX, WIDGET_LAYOUT_SLIDER,
};
use eden_client::options::{OptionsPrefs, PrefId};

/// "Snap to Frame"'s choices: none, then
/// GWToolbox's `available_frame_labels` in its order
/// ([`crate::game::widget_place::SNAP_FRAMES`]), each stored as its number.
pub static SNAP_CHOICES: [(Text, u32); 10] = {
    use eden_client::eden_text::EdenText as T;
    [
        (Text::Eden(T::OptionsTbSnapNone), 0),
        (Text::Eden(T::OptionsTbSnapCompass), 1),
        (Text::Eden(T::OptionsTbSnapEffects), 2),
        (Text::Eden(T::OptionsTbSnapInventory), 3),
        (Text::Eden(T::OptionsTbSnapMissionMap), 4),
        (Text::Eden(T::OptionsTbSnapQuestLog), 5),
        (Text::Eden(T::OptionsTbSnapSkillbar), 6),
        (Text::Eden(T::OptionsTbSnapTarget), 7),
        (Text::Eden(T::OptionsTbSnapUpkeep), 8),
        (Text::Eden(T::OptionsTbSnapWeaponBar), 9),
    ]
};

/// An element's "Snap to Frame" list and its
/// "Snap Offset" drag as an x and a y slider (device px, signed), the three
/// prefs `[frame, x, y]` (`ToolboxUIElement.cpp` 378-410).
#[must_use]
pub fn snap_rows([frame, x, y]: [PrefId; 3]) -> [Row; 3] {
    use eden_client::eden_text::EdenText as T;
    use eden_client::options::widget_snap::OFFSET_MAX;
    let offset = |text, pref| Row::Slider {
        name: SNAP_SLIDER,
        text: Text::Eden(text),
        pref,
        min: 0,
        max: OFFSET_MAX,
    };
    [
        Row::Drop {
            name: SNAP_DROP,
            text: Text::Eden(T::OptionsTbSnapToFrame),
            pref: frame,
            items: &SNAP_CHOICES,
        },
        offset(T::OptionsTbSnapOffsetX, x),
        offset(T::OptionsTbSnapOffsetY, y),
    ]
}

/// Toolbox window `slot`'s layout rows
/// (`ToolboxUIElement.cpp` 463-498): the four boxes, then GWToolbox's two
/// size drags as a width and a height slider each (device px, 0 = keep).
/// The close box and the collapse sizes need the title bar
/// (`has_titlebar`, `ImGui` draws both in it).
/// First, as GWToolbox (413-460), its
/// "Position" and "Size" drags as two sliders each (device px, the
/// window's own, [`crate::game::toolbox::sync_geometry`]) and "Lock
/// Position" / "Lock Size" (`slider_enabled` greys the drags they lock).
#[must_use]
pub fn toolbox_window_rows(slot: u8) -> [Row; 17] {
    use eden_client::eden_text::EdenText as T;
    use eden_client::options::toolbox_window as f;
    let pref = |field| PrefId::ToolboxWindow(slot, field);
    let check = |text, field, enabled_by| Row::Check {
        name: TOOLBOX_WINDOW_BOX,
        text: Text::Eden(text),
        pref: pref(field),
        inverted: false,
        enabled_by,
    };
    let size = |text, field| Row::Slider {
        name: TOOLBOX_WINDOW_SLIDER,
        text: Text::Eden(text),
        pref: pref(field),
        min: 0,
        max: f::SIZE_MAX_PX,
    };
    let titlebar = Some(pref(f::TITLEBAR));
    let [snap, snap_x, snap_y] = snap_rows([f::SNAP_FRAME, f::SNAP_X, f::SNAP_Y].map(pref));
    [
        snap,
        snap_x,
        snap_y,
        size(T::OptionsTbPositionX, f::POS_X),
        size(T::OptionsTbPositionY, f::POS_Y),
        size(T::OptionsTbSizeW, f::SIZE_W),
        size(T::OptionsTbSizeH, f::SIZE_H),
        check(T::OptionsTbLockPosition, f::LOCK_MOVE, None),
        check(T::OptionsTbLockSize, f::LOCK_SIZE, None),
        check(T::OptionsTbShowTitlebar, f::TITLEBAR, None),
        check(T::OptionsTbShowClose, f::CLOSE, titlebar),
        check(T::OptionsTbAutoSize, f::AUTO_SIZE, None),
        check(T::OptionsTbCollapseResize, f::COLLAPSE_RESIZE, titlebar),
        size(T::OptionsTbCollapsedW, f::COLLAPSED_W),
        size(T::OptionsTbCollapsedH, f::COLLAPSED_H),
        size(T::OptionsTbExpandedW, f::EXPANDED_W),
        size(T::OptionsTbExpandedH, f::EXPANDED_H),
    ]
}

/// A slider (or a
/// drop list) is enabled, except a breakout position's while its element's
/// lock is on (GWToolbox draws the "Breakout position" drag only `if
/// (!lock_breakout_button)`).
pub(super) fn slider_enabled(pref: PrefId, prefs: &OptionsPrefs) -> bool {
    use eden_client::options::{breakout, toolbox_window as tw, widget_snap};
    match pref {
        PrefId::Breakout(slot, field) if field != breakout::LOCK => {
            !prefs.on(PrefId::Breakout(slot, breakout::LOCK))
        }
        // "Position" while "Lock
        // Position" is off, "Size" while neither "Lock Size" nor "Auto
        // Size" is on (`BeginDisabled(lm)` / `(ls || as_)`, 406 / 429).
        // "Position" also while not snapped
        // (GWToolbox draws "Snap Offset" in its place, 407-411); "Snap to
        // Frame" while "Lock Position" is off (`BeginDisabled(lm)`, 375),
        // "Snap Offset" while snapped and not locked.
        PrefId::ToolboxWindow(slot, tw::POS_X | tw::POS_Y) => {
            !prefs.on(PrefId::ToolboxWindow(slot, tw::LOCK_MOVE))
                && !prefs.on(PrefId::ToolboxWindow(slot, tw::SNAP_FRAME))
        }
        PrefId::ToolboxWindow(slot, tw::SNAP_FRAME) => {
            !prefs.on(PrefId::ToolboxWindow(slot, tw::LOCK_MOVE))
        }
        PrefId::ToolboxWindow(slot, tw::SNAP_X | tw::SNAP_Y) => {
            !prefs.on(PrefId::ToolboxWindow(slot, tw::LOCK_MOVE))
                && prefs.on(PrefId::ToolboxWindow(slot, tw::SNAP_FRAME))
        }
        // The widgets' lock is the one "Unlock Move All" switch (they are
        // locked by default, as GWToolbox's `ToolboxWidget.h` 7): each its
        // own "Lock Position" / "Lock Size", greying the rows as a window's.
        PrefId::WidgetSnap(widget, field) => {
            use widget_snap as ws;
            let on = |f| prefs.on(PrefId::WidgetSnap(widget, f));
            match field {
                ws::FRAME => !on(ws::LOCK_MOVE),
                ws::X | ws::Y => !on(ws::LOCK_MOVE) && on(ws::FRAME),
                ws::POS_X | ws::POS_Y => !on(ws::LOCK_MOVE) && !on(ws::FRAME),
                ws::SIZE_W | ws::SIZE_H => !on(ws::LOCK_SIZE),
                _ => true,
            }
        }
        PrefId::ToolboxWindow(slot, tw::SIZE_W | tw::SIZE_H) => {
            !prefs.on(PrefId::ToolboxWindow(slot, tw::LOCK_SIZE))
                && !prefs.on(PrefId::ToolboxWindow(slot, tw::AUTO_SIZE))
        }
        _ => true,
    }
}

/// `rows` with each "Show breakout button"
/// box followed by its element's [`breakout_rows`].
pub(super) fn with_breakout_rows(rows: &[Row]) -> Vec<Row> {
    use eden_client::options::breakout;
    let mut out = Vec::with_capacity(rows.len());
    for &row in rows {
        out.push(row);
        if let Row::Check {
            pref: PrefId::Eden(shown),
            ..
        } = row
            && let Some(slot) = breakout::slot_of(shown)
        {
            out.extend(breakout_rows(slot, shown));
            // A widget's snap rows.
            if let Some(w) = eden_client::options::widget_snap::widget_of(shown) {
                use eden_client::options::widget_snap as ws;
                out.extend(snap_rows([ws::FRAME, ws::X, ws::Y].map(|f| ws::pref(w, f))));
                out.extend(widget_layout_rows(w));
            }
        }
    }
    out
}

/// Widget `widget`'s "Position" (and, when
/// resizable, "Size") drags as two sliders each, device px, then "Lock
/// Position" (and "Lock Size") (`ToolboxUIElement.cpp` 413-458), as a
/// toolbox window's ([`toolbox_window_rows`]).
#[must_use]
pub fn widget_layout_rows(widget: u8) -> Vec<Row> {
    use eden_client::eden_text::EdenText as T;
    use eden_client::options::toolbox_window::SIZE_MAX_PX;
    use eden_client::options::widget_snap as ws;
    let pref = |field| ws::pref(widget, field);
    let slider = |text, field| Row::Slider {
        name: WIDGET_LAYOUT_SLIDER,
        text: Text::Eden(text),
        pref: pref(field),
        min: 0,
        max: SIZE_MAX_PX,
    };
    let check = |text, field| Row::Check {
        name: WIDGET_LAYOUT_BOX,
        text: Text::Eden(text),
        pref: pref(field),
        inverted: false,
        enabled_by: None,
    };
    let resizable = ws::RESIZABLE
        .get(usize::from(widget))
        .copied()
        .unwrap_or(false);
    let mut rows = vec![
        slider(T::OptionsTbPositionX, ws::POS_X),
        slider(T::OptionsTbPositionY, ws::POS_Y),
    ];
    if resizable {
        rows.push(slider(T::OptionsTbSizeW, ws::SIZE_W));
        rows.push(slider(T::OptionsTbSizeH, ws::SIZE_H));
    }
    rows.push(check(T::OptionsTbLockPosition, ws::LOCK_MOVE));
    if resizable {
        rows.push(check(T::OptionsTbLockSize, ws::LOCK_SIZE));
    }
    rows
}

/// Element `slot`'s breakout rows under its
/// "Show breakout button" box `shown` (`ToolboxUIElement.cpp` 514-531):
/// "Lock breakout button position" (needs the button), then GWToolbox's
/// "Breakout position" drag as an x and a y slider (device px).
#[must_use]
pub fn breakout_rows(slot: u8, shown: eden_client::options::EdenPref) -> [Row; 3] {
    use eden_client::eden_text::EdenText as T;
    use eden_client::options::breakout as f;
    let pref = |field| PrefId::Breakout(slot, field);
    let position = |text, field| Row::Slider {
        name: BREAKOUT_SLIDER,
        text: Text::Eden(text),
        pref: pref(field),
        min: 0,
        max: f::POS_MAX_PX,
    };
    [
        Row::Check {
            name: BREAKOUT_BOX,
            text: Text::Eden(T::OptionsBreakoutLock),
            pref: pref(f::LOCK),
            inverted: false,
            enabled_by: Some(PrefId::Eden(shown)),
        },
        position(T::OptionsBreakoutX, f::X),
        position(T::OptionsBreakoutY, f::Y),
    ]
}
