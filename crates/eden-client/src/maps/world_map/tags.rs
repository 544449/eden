//! Location tags: the style state, the enable rule, the visibility flags and
//! the creation/cull pass. Flag bit 1
//! makes the icon, bit 2 the name label (`super::draw`).

use crate::maps::transform::Rect4u;

use super::view::{ViewState, WorldInputs, WorldMapView};
use super::zone::{
    FLAG_HIDDEN, FLAG_LANDMARK, KIND_GUILD_HALL, ZoneMapData, mission_icon_position, resolve_alias,
};

/// The tag **style** state. It picks which tag art is shown, not whether tags
/// show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagStyle {
    /// `0`, set by the zoom-out and at `p >= 0.8` of a zoom-in.
    Detail,
    /// `1`, between the two thresholds of either zoom.
    Switching,
    /// `2`, set by the zoom-in and at `p >= 0.6` of a zoom-out.
    Overview,
    /// `3`, the create value, never stored again.
    Initial,
}

/// The style every tag is given: `true`
/// (overview style) iff the view state is [`ViewState::ZoomedOut`], or
/// [`ViewState::ZoomingIn`] with [`TagStyle::Overview`], or
/// [`ViewState::ZoomingOut`] with [`TagStyle::Switching`] or
/// [`TagStyle::Overview`].
#[must_use]
pub fn overview_style(state: ViewState, style: TagStyle) -> bool {
    match state {
        ViewState::ZoomedOut => true,
        ViewState::ZoomingIn => style == TagStyle::Overview,
        ViewState::ZoomingOut => matches!(style, TagStyle::Switching | TagStyle::Overview),
        ViewState::DragScrolling | ViewState::ZoomedIn | ViewState::Created => false,
    }
}

/// Tags are enabled only in [`ViewState::ZoomedIn`],
/// [`ViewState::ZoomedOut`] and [`ViewState::Created`], so they are off
/// through every zoom and every drag.
#[must_use]
pub fn tags_enabled(state: ViewState) -> bool {
    matches!(
        state,
        ViewState::ZoomedIn | ViewState::ZoomedOut | ViewState::Created
    )
}

/// The per-character inputs of the tag flags.
#[derive(Clone, Copy, Debug, Default)]
pub struct TagContext<'a> {
    /// Whether mission `m` is unlocked, one entry per mission (the caller
    /// decodes `148 MissionBitsInit`). A mission past the end is locked.
    pub unlocked: &'a [bool],
    /// The selected challenge's mission when there is one; `None` is no mission.
    pub selected: Option<u32>,
}

/// The tag flags of `m`:
///
/// ```text
/// alias step; (a, b, c) by type: 2 → (1,0,0); 14 → (0,0,0); 17, 18 → (0,1,0); else (1,1,1)
/// locked = !(flags & 0x10000) && !unlocked[m]; here = b && icon == (0, 0)
/// hidden = (flags & 0x20) || locked || here
/// bit 0 = c && !hidden; bit 1 = b && !hidden; bit 2 = a && (m == selected || !hidden)
/// ```
///
/// Bit 0 gates click and travel; bits 1 and 2 decide whether a tag
/// exists: bit 1 its icon, bit 2 its name label (`super::draw`).
/// `None` where the client refuses (an alias outside the table) or `m` is outside
/// `zones`.
#[must_use]
pub fn mission_tag_flags(zones: &[ZoneMapData], mission: u32, ctx: &TagContext<'_>) -> Option<u32> {
    let (m, md) = resolve_alias(zones, mission)?;
    let (a, b, c) = match md.kind {
        2 => (true, false, false),
        14 => (false, false, false),
        17 | 18 => (false, true, false),
        _ => (true, true, true),
    };
    let selected = ctx.selected == Some(m);
    let unlocked = usize::try_from(m)
        .ok()
        .and_then(|i| ctx.unlocked.get(i))
        .copied()
        .unwrap_or(false);
    let locked = md.flags & FLAG_LANDMARK == 0 && !unlocked;
    let here = b && md.icon == [0, 0];
    let hidden = md.flags & FLAG_HIDDEN != 0 || locked || here;
    let mut flags = 0;
    if c && !hidden {
        flags |= 1;
    }
    if b && !hidden {
        flags |= 2;
    }
    if a && (selected || !hidden) {
        flags |= 4;
    }
    Some(flags)
}

/// The tag pass's three session inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagEnvironment {
    /// The port list (`super::ports`)
    /// returned a non-empty list. While it is empty, landmark (`0x10000`)
    /// zones have no tag.
    pub has_ports: bool,
    /// The only guild-hall (type 4) zone that keeps a tag; `None`: no guild
    /// hall keeps one.
    pub kept_guild_hall: Option<u32>,
    /// The player is prebuilt (the port list, `super::ports`). In world 3, when it
    /// is 0 and the list above is empty, every non-guild-hall tag is
    /// destroyed.
    pub prebuilt: bool,
}

/// One location tag that exists, with its style and enable (both follow the current state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocationTag {
    /// The mission.
    pub mission: u32,
    /// Overview style.
    pub overview_style: bool,
    /// [`tags_enabled`].
    pub enabled: bool,
}

/// The tag cull's margins, frame units:
/// `±200` in `x`, `±100` in `y`.
const CULL_MARGIN_X: f32 = 200.0;
/// See [`CULL_MARGIN_X`].
const CULL_MARGIN_Y: f32 = 100.0;
/// The world whose tags can remove
/// wholesale.
const WORLD_BATTLE_ISLES: u32 = 3;

impl WorldMapView {
    /// The tag pass, culled or not. The `world_map` module docs
    /// list the branches; a zone missing from `zones` is left as it is.
    /// The keep test `lo <= p < hi` rejects a NaN position as the client's
    /// first (inclusive) compare does.
    pub(super) fn tag_pass(&mut self, cull: bool, inputs: &WorldInputs<'_>) {
        let [fw, fh] = self.frame_size;
        if fw == 0.0 || fh == 0.0 {
            return;
        }
        let view = self.view_rect_now();
        let (vw, vh) = (view.x1 - view.x0, view.y1 - view.y0);
        let lo_x = (-CULL_MARGIN_X / fw) * vw + view.x0;
        let lo_y = (-CULL_MARGIN_Y / fh) * vh + view.y0;
        let hi_x = (CULL_MARGIN_X / fw) * vw + view.x1;
        let hi_y = vh * (CULL_MARGIN_Y / fh) + view.y1;
        let env = inputs.tag_environment;
        let world_kill = self.world == WORLD_BATTLE_ISLES && !env.prebuilt && !env.has_ports;
        for &m in inputs.world_missions {
            let Some(md) = usize::try_from(m).ok().and_then(|i| inputs.zones.get(i)) else {
                continue;
            };
            let empty = md.icon == [0, 0]
                && md.rect_a == Rect4u::default()
                && md.rect_b == Rect4u::default();
            let mut keep = !(empty || (md.flags & FLAG_LANDMARK != 0 && !env.has_ports));
            if keep && world_kill && md.kind != KIND_GUILD_HALL {
                keep = false;
            }
            if keep && md.kind == KIND_GUILD_HALL && env.kept_guild_hall != Some(m) {
                keep = false;
            }
            if keep {
                let flags = mission_tag_flags(inputs.zones, m, &inputs.tag_context).unwrap_or(0);
                if flags & 6 == 0 {
                    keep = false;
                } else if cull {
                    let p = mission_icon_position(inputs.zones, m, inputs.mission_map)
                        .unwrap_or_default();
                    let inside = lo_x <= p.x && lo_y <= p.y && p.x < hi_x && p.y < hi_y;
                    keep = inside;
                }
            }
            if !keep {
                self.tags.retain(|&t| t != m);
            } else if !self.tags.contains(&m) {
                self.tags.push(m);
            }
        }
    }
}
