//! The world map's context menu: the quest menu (set active, travel, wiki)
//! and the custom marker's Place / Remove.

use eden_client::maps::marker::CustomMarker;
use eden_client::ui_strings::StringKey;
use eden_ui::game::world_map::MapMenu;

/// The open context menu: where it was opened (the marker's point, when
/// offered) and the quest it is for.
#[derive(Debug)]
pub(super) struct OpenMenu {
    pub(super) menu: MapMenu,
    pub(super) marker: Option<CustomMarker>,
    pub(super) quest: Option<(u32, u32)>,
    /// The click (world map) and a point's reach.
    pub(super) carto: Option<([f32; 2], f32)>,
}

/// The quest menu's entries: "Set active quest".
pub const MENU_SET_ACTIVE: u32 = 2;

/// "Travel to nearest outpost".
pub const MENU_TRAVEL: u32 = 3;

/// "Guild Wars Wiki".
pub const MENU_WIKI: u32 = 4;

/// GWToolbox's `HoveredQuestContextMenu` (`WorldMapWidget.cpp:263-310`):
/// Set active quest, Travel to nearest outpost, "Guild Wars Wiki" (opened by
/// `super::super::wiki`).
pub fn quest_entries() -> Vec<(u32, StringKey)> {
    use eden_client::eden_text::EdenText;
    let key = |text| StringKey::Eden { text, num: None };
    vec![
        (MENU_SET_ACTIVE, key(EdenText::MapSetActiveQuest)),
        (MENU_TRAVEL, key(EdenText::MapTravelNearest)),
        (MENU_WIKI, key(EdenText::MapQuestWiki)),
    ]
}

/// A custom-marker change from the map's context menu (local only).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MarkerAction {
    /// "Place Marker" at this point.
    Place(CustomMarker),
    /// "Remove Marker".
    Remove,
}

/// The context menu's values.
pub const MENU_PLACE: u32 = 0;

/// See [`MENU_PLACE`].
pub const MENU_REMOVE: u32 = 1;

/// The context menu's entries: Place, and Remove while one is placed
/// (`ContextMenuMarkerButtons`, `WorldMapWidget.cpp:226-242`).
pub fn marker_entries(placed: bool) -> Vec<(u32, StringKey)> {
    use eden_client::eden_text::EdenText;
    let key = |text| StringKey::Eden { text, num: None };
    let mut entries = vec![(MENU_PLACE, key(EdenText::MapPlaceMarker))];
    if placed {
        entries.push((MENU_REMOVE, key(EdenText::MapRemoveMarker)));
    }
    entries
}
