//! The world map's cursors: the art the world map sets on
//! its own frame by view state, and the art a
//! travel icon sets on its frame. The
//! path strings decoded as file ids
//! (`w1·0xFF00 + w0 − 0xFF00FF`):
//!
//! | Art | Hotspot | Set by |
//! |---|---|---|
//! | [`ZOOMED_IN`] 52795 | `{11, 11}` | the map's create opening zoomed in on a zoomable world; a mouse up ending a drag, zoomable; the zoom-in's advance at `p ≥ 1` |
//! | [`ZOOMED_OUT`] 52793 | `{11, 11}` | the create opening zoomed out; the zoom-out's advance at `p ≥ 1` |
//! | [`GRAB`] 89821 | `{6, 6}` | the move to drag-scrolling; the mission map's drag (its mouse down) |
//! | none (the arrow) | — | a mouse up ending a drag on a world that is not zoomable: the default cursor; the mission map's mouse up |
//! | [`LOCATION`] 36880 | `{0, 0}` | a location icon's create when the mission's tag flags `& 1` (the travel icon) |
//!
//! The zooms set nothing until they end, so the cursor stays what it was
//! while a zoom runs.

use crate::maps::world_map::ViewState;

/// Zoomed in (path `0xcf3a 0x100`).
pub const ZOOMED_IN: u32 = 52_795;
/// Zoomed out (`0xcf38 0x100`).
pub const ZOOMED_OUT: u32 = 52_793;
/// Drag-scrolling (`0x60dc 0x101`).
pub const GRAB: u32 = 89_821;
/// A travel icon's own cursor (`0x910f 0x100`).
pub const LOCATION: u32 = 36_880;
/// The zoom cursors' hotspot.
pub const ZOOM_HOTSPOT: [u16; 2] = [11, 11];
/// The grab cursor's hotspot.
pub const GRAB_HOTSPOT: [u16; 2] = [6, 6];
/// The travel icon cursor's hotspot.
pub const LOCATION_HOTSPOT: [u16; 2] = [0, 0];

/// The hotspot the world map or a location icon registers with `art`.
#[must_use]
pub const fn hotspot(art: u32) -> [u16; 2] {
    match art {
        GRAB => GRAB_HOTSPOT,
        LOCATION => LOCATION_HOTSPOT,
        _ => ZOOM_HOTSPOT,
    }
}

/// The map frame's cursor in `state` on a world that is `zoomable` or not;
/// `previous` is what it showed last frame (a running zoom keeps it).
/// `None`: the frame's default, the arrow.
#[must_use]
pub const fn map_cursor(state: ViewState, zoomable: bool, previous: Option<u32>) -> Option<u32> {
    match state {
        ViewState::DragScrolling => Some(GRAB),
        ViewState::ZoomedIn if zoomable => Some(ZOOMED_IN),
        ViewState::ZoomedIn => None,
        ViewState::ZoomedOut => Some(ZOOMED_OUT),
        ViewState::ZoomingIn | ViewState::ZoomingOut | ViewState::Created => previous,
    }
}

/// A travel icon's cursor: [`LOCATION`] when its mission's tag flags have
/// bit 0, else none (the map's shows through).
#[must_use]
pub const fn location_cursor(tag_flags: u32) -> Option<u32> {
    if tag_flags & 1 != 0 {
        Some(LOCATION)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Zoomed in shows the zoom-out magnifier on a zoomable world and the arrow
    /// on one that is not; zoomed out the zoom-in one; a drag the grab hand; a
    /// running zoom keeps the last. Fails when the arrow shows everywhere.
    #[test]
    fn the_map_cursor_follows_the_view_state() {
        use ViewState::*;
        assert_eq!(map_cursor(ZoomedIn, true, None), Some(ZOOMED_IN));
        assert_eq!(map_cursor(ZoomedIn, false, Some(GRAB)), None);
        assert_eq!(map_cursor(ZoomedOut, true, None), Some(ZOOMED_OUT));
        assert_eq!(map_cursor(DragScrolling, false, None), Some(GRAB));
        assert_eq!(
            map_cursor(ZoomingIn, true, Some(ZOOMED_OUT)),
            Some(ZOOMED_OUT)
        );
        assert_eq!(
            map_cursor(ZoomingOut, true, Some(ZOOMED_IN)),
            Some(ZOOMED_IN)
        );
        assert_eq!(hotspot(GRAB), [6, 6]);
        assert_eq!(hotspot(ZOOMED_OUT), [11, 11]);
        assert_eq!(location_cursor(0b11), Some(LOCATION));
        assert_eq!(location_cursor(0b10), None);
    }
}
