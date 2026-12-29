//! Per-zone data the world map reads, the A/B rect choice at open, instance
//! mode, the inset rect and the mission icon position.

use crate::maps::transform::{Rect4f, Rect4u, WORLD_MAP_UNIT, WorldMapPos, mission_world_rect};

use super::u32_f32;

/// `md.flags & 0x20`: the location is hidden outright.
pub(super) const FLAG_HIDDEN: u32 = 0x20;
/// `md.flags & 0x10000`: always unlocked, and travel is refused.
pub(super) const FLAG_LANDMARK: u32 = 0x1_0000;
/// `md.flags & 0x08000000`: `md.alias` names the zone that stands for this
/// one.
pub(crate) const FLAG_ALIAS: u32 = 0x0800_0000;
/// `md.kind == 4`: a guild hall.
pub(super) const KIND_GUILD_HALL: u32 = 4;

/// The fields of one mission data row (the row count stands for "no mission") that the world map
/// reads. Extracted from the executable's tables; here an input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZoneMapData {
    /// The world.
    pub world: u32,
    /// The declared type (`4` guild hall, the tag pass's `2`, `14`, `17`, `18`).
    pub kind: u32,
    /// `0x20` hidden, `0x10000` landmark, `0x08000000` alias.
    pub flags: u32,
    /// The challenge that gates the displayed type (`0x5b6` = none; the
    /// displayed mission type).
    pub challenge: u32,
    /// Read only under `0x08000000`; an alias outside the table (the row count
    /// is the client's "no mission") is refused.
    pub alias: u32,
    /// The icon position in world-map units; `(0, 0)` is none.
    pub icon: [u32; 2],
    /// Rect **A**: used when the current map is 0.
    pub rect_a: Rect4u,
    /// Rect **B**: used otherwise.
    pub rect_b: Rect4u,
}

impl ZoneMapData {
    /// `kind == 4`: a guild hall. With the current zone's row this is
    /// the mission type 4, which gives the
    /// world map its Leave Guild Hall button.
    #[must_use]
    pub const fn is_guild_hall(&self) -> bool {
        self.kind == KIND_GUILD_HALL
    }
}

/// One alias step, as the travel callers
/// and the tag flags do it: under
/// `0x08000000` the zone is replaced by `md.alias`, once. The client requires
/// that the alias is not the mission table's row count (its "no mission");
/// Eden returns `None` for any alias outside `zones`, and for a mission
/// outside `zones`.
#[must_use]
pub fn resolve_alias(zones: &[ZoneMapData], mission: u32) -> Option<(u32, &ZoneMapData)> {
    let md = zones.get(usize::try_from(mission).ok()?)?;
    if md.flags & FLAG_ALIAS == 0 {
        return Some((mission, md));
    }
    let target = zones.get(usize::try_from(md.alias).ok()?)?;
    Some((md.alias, target))
}

/// The centre of a `Rect4u`: `u32` sums, converted, `* 0.5`.
pub(super) fn rect_centre(r: Rect4u) -> WorldMapPos {
    WorldMapPos {
        x: u32_f32(r.x0.wrapping_add(r.x1)) * 0.5,
        y: u32_f32(r.y0.wrapping_add(r.y1)) * 0.5,
    }
}

/// The mission icon position of `m`: the
/// zone's icon unless both coordinates are 0, else the centre of the rect
/// the mission world rect selects for `mission_map`
/// (the current map), or `(0, 0)` when it has none. No alias step.
/// `None` for a mission outside `zones`.
#[must_use]
pub fn mission_icon_position(
    zones: &[ZoneMapData],
    mission: u32,
    mission_map: u32,
) -> Option<WorldMapPos> {
    let md = zones.get(usize::try_from(mission).ok()?)?;
    if md.icon != [0, 0] {
        return Some(WorldMapPos {
            x: u32_f32(md.icon[0]),
            y: u32_f32(md.icon[1]),
        });
    }
    let rect = mission_world_rect(md.rect_a, md.rect_b, mission_map).unwrap_or_default();
    Some(rect_centre(rect))
}

/// What the create tail sets from the current zone (when
/// not observer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZonePlacement {
    /// The rect [`mission_world_rect`] selects, or the degenerate `{icon,
    /// icon}` when the zone has none.
    pub rect: Rect4u,
    /// Instance mode.
    pub instance_mode: bool,
    /// Instance mode and an icon other than `(0, 0)`: the inset is offered.
    pub offer_inset: bool,
}

/// The zone rect and instance mode for zone `md` on a continent with
/// `bounds`, with `mission_map` the current map.
///
/// The rect is A when `mission_map == 0`, B otherwise, each falling back to
/// the other when all-zero. Assumed: 0 means an outpost-type instance and 1 an
/// explorable one; nothing here gives A or B a placement meaning.
///
/// Instance mode is `bounds.y1 < y0` (`u32`), `y0` only. The `y0`
/// tested is the **selected** rect's, read before the all-zero rect is
/// replaced, so a zone with no rect is never in instance mode.
#[must_use]
pub fn zone_placement(md: &ZoneMapData, mission_map: u32, bounds: Rect4u) -> ZonePlacement {
    let selected = mission_world_rect(md.rect_a, md.rect_b, mission_map);
    let [ix, iy] = md.icon;
    let rect = selected.unwrap_or(Rect4u {
        x0: ix,
        y0: iy,
        x1: ix,
        y1: iy,
    });
    let tested_y0 = selected.map_or(0, |r| r.y0);
    let instance_mode = bounds.y1 < tested_y0;
    ZonePlacement {
        rect,
        instance_mode,
        offer_inset: instance_mode && md.icon != [0, 0],
    }
}

/// The 28-frame-unit gutter of the inset
/// (the same gutter as the info panel).
const INSET_GUTTER: f32 = 28.0;

/// The mission-map inset's rect in world-map units,
/// with `map` the loaded map's rect and
/// `icon` the current zone's icon position:
///
/// ```text
/// span = ((map.x1 − map.x0) / 96, (map.y1 − map.y0) / 96)
/// half = ((bounds.x1 − bounds.x0) · 0.5, …) // u32 subtract
/// x0 = half.x <= icon.x ? icon.x − span.x − 28 : icon.x + 28 // and y
/// ```
///
/// The test is against **half the continent's extent**, not its centre; the
/// two differ where the bounds do not start at 0 (worlds 1, 3, 5).
#[must_use]
pub fn inset_rect(icon: [u32; 2], map: Rect4f, bounds: Rect4u) -> Rect4f {
    let span = (
        (map.x1 - map.x0) / WORLD_MAP_UNIT,
        (map.y1 - map.y0) / WORLD_MAP_UNIT,
    );
    let half = (
        u32_f32(bounds.x1.wrapping_sub(bounds.x0)) * 0.5,
        u32_f32(bounds.y1.wrapping_sub(bounds.y0)) * 0.5,
    );
    let axis = |half: f32, icon: f32, span: f32| -> f32 {
        if half <= icon {
            icon - span - INSET_GUTTER
        } else {
            icon + INSET_GUTTER
        }
    };
    let x0 = axis(half.0, u32_f32(icon[0]), span.0);
    let y0 = axis(half.1, u32_f32(icon[1]), span.1);
    Rect4f {
        x0,
        y0,
        x1: x0 + span.0,
        y1: y0 + span.1,
    }
}
