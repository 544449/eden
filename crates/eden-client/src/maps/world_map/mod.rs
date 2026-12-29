//! The world map (`M`) as a pure view model: the view state machine, its input, the location-tag style,
//! enable, creation and cull, the player icon, the zone-rect choice,
//! instance mode and the travel request. Renderer-neutral and deterministic:
//! time arrives as `dt`, input as values, and nothing is sent anywhere
//! — travel is a returned [`TravelRequest`].
//!
//! Transforms are reused from [`crate::maps::transform`] and never
//! redefined here: [`crate::maps::transform::mission_world_rect`] (the A/B
//! choice), [`crate::maps::transform::game_to_world_map`],
//! [`crate::maps::transform::world_map_view_rect`],
//! [`crate::maps::transform::clamp_focus`],
//! [`crate::maps::transform::world_map_to_frame`] and
//! [`crate::maps::transform::frame_to_world_map`]; the icon's normalisation is
//! [`eden_compat::table_inv_sqrt`], the client's table.
//!
//! # What is built
//!
//! | here |
//! |---|
//! | [`ViewState`], [`WorldMapView::advance`] |
//! | the zoom animation (in, out): the `0.6` test is `>=` (see below) |
//! | [`WorldMapView::open`] (create, create tail) |
//! | input |
//! | [`TagStyle`], [`overview_style`], [`tags_enabled`] |
//! | [`mission_tag_flags`] |
//! | the tag pass |
//! | the player icon |
//! | [`zone_placement`] (create tail) |
//! | [`inset_rect`] |
//! | [`mission_icon_position`] |
//! | [`WorldMapView::travel`] (travel attempt, notify); assumed: the close on timer 0 |
//!
//! Not built here: the tile grids, coverage, the world data extraction (the
//! bounds arrive as an input and `zoomable` is computed from them),
//! `icon_layers`, the inset window itself and key `0xb6` (the map window), the
//! info panel, the developer teleport (key `0x54`), the zoom multiplier and
//! every map-view push. The cursors are [`crate::maps::cursor`]'s. Tag-flag bit
//! 1 makes the tag's icon and bit 2 its name label ([`draw`]). Values the
//! client reads from its tables arrive as inputs: the continent `bounds`, the
//! zone table ([`ZoneMapData`]) and the world's mission list.
//!
//! # Client quirks
//!
//! - **Zoom-out's `0.6` test is `p >= 0.6`, not strict.**
//!   The client compares `p` against `0.6f` and proceeds when `0.6 < p` or
//!   `0.6 == p`, not only on strict `> 0.6`.
//! - **Instance mode tests the selected rect's `y0` before the all-zero
//!   rect is replaced by `{icon, icon}`**. So a zone with no rect never enters
//!   instance mode, wherever its icon is.
//! - **The create tail clamps the focus** whenever it moves
//!   it, against the create-time frame size `(1, 1)`.
//! - **A move that starts a drag also scrolls** in the same message: the state
//!   is tested after the drag transition. The first move after create seeds
//!   both the press and the last position (the `(+Inf, +Inf)` sentinel is never
//!   subtracted).
//! - **The tag pass**: a frame of zero width or height skips it entirely;
//!   the cull position is the mission icon position of `m`, and the kept range is
//!   `lo <= icon < hi` on each axis (inclusive below, exclusive above),
//!   with `lo = (−200/W)·(x1 − x0) + x0`, `hi = (200/W)·(x1 − x0) + x1`, and
//!   `±100/H` in `y`. It creates or destroys only the zones in the world's
//!   list; a tag that passes and exists is left alone.
//! - **Tag passes run** on a view-rect recompute in the advance, on every
//!   scroll, at the end of a zoom-in, culled; and unculled from
//!   the zoom-out. The size message culls in states 0, 1 and 2 and unculls
//!   otherwise. Since every state or style change re-sends the style and enable
//!   to every tag (they follow each store), a tag's style and enable are a
//!   function of the current state; [`WorldMapView::tags`] computes them so.
//! - The zoom constants are `f32` values (`0.4`, `0.8`, `0.19999999`, `3.0`),
//!   so each step is one `f32` operation.
//!
//! # Invalid rects
//!
//! The client's world-to-frame transform asserts on an invalid view rect. This
//! model does not rely on it: the zone rect's availability is checked before
//! [`crate::maps::transform::game_to_world_map`] is called, and where the frame
//! transforms report an invalid view rect (`None`) the step that needed them is
//! skipped and the rest of the message still runs.
//!
//! # Ordering this model chooses (assumed)
//!
//! [`WorldMapView::advance`] runs the frame timers before the rest of the
//! frame's advance. The client's frame timers run from the timer pass; its
//! order against the frame's own advance message is not known.

pub mod art_fade;
pub mod capture;
pub mod district;
pub mod draw;
mod elite_bosses;
pub mod elites;
pub mod frontier;
mod icon;
pub mod icons;
pub mod nearest;
pub mod ports;
pub mod tables;
mod tags;
mod travel;
mod view;
pub(crate) mod zone;
mod zoom;

pub use crate::maps::transform::{Rect4f, Rect4u, WorldMapPos};
pub use icon::{AgentSample, IconPlacement, PlayerSample};
pub use tags::{
    LocationTag, TagContext, TagEnvironment, TagStyle, mission_tag_flags, overview_style,
    tags_enabled,
};
pub use travel::TravelRequest;
pub use view::{AdvanceEvents, Fade, ViewState, WorldInputs, WorldMapError, WorldMapView};
pub use zone::{
    ZoneMapData, ZonePlacement, inset_rect, mission_icon_position, resolve_alias, zone_placement,
};

/// `u32` → `f32` as the client converts it.
#[allow(clippy::cast_precision_loss, reason = "the client's u32 → float")]
fn u32_f32(v: u32) -> f32 {
    v as f32
}

#[cfg(test)]
mod tests;
