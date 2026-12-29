//! What the world map draws over its tags: the quest markers and arrows,
//! the elite markers, the locked-area discs and the hover tips.

use std::collections::HashMap;

use eden_client::maps::world_map::tables::MapTables;
use eden_client::maps::world_map::{ViewState, WorldMapPos, mission_icon_position};
use eden_client::ui_missions::MissionNames;
use eden_ui::game::world_map::WorldMapDraw;
use eden_ui::game::{Resources, Tree};

use super::tags::{hit_tag, tag_icon};
use super::{Open, PanelPrefs, WorldMapHost};

/// One quest of the log that is not the active one, as
/// GWToolbox's `DrawQuestMarkerOnWorldMap` reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuestMark {
    /// `mapTo`.
    pub map_to: u32,
    /// Its marker (a point of the current zone) on the world map, when it
    /// has one.
    pub at: Option<eden_client::maps::world_map::WorldMapPos>,
    /// `mapTo` is the current zone.
    pub here: bool,
}

/// The locked-area disc's radius (`8.f * ui_scale.x`),
/// frame units.
const LOCKED_DISC_RADIUS: f32 = 8.0;

/// The quest texture's left half, the marker.
const MARKER_UV: [f32; 4] = [0.0, 0.0, 0.5, 1.0];

/// …and its right half, the arrow (GWToolbox's `CalculateUVCoords(0.5, 1.0)`).
const ARROW_UV: [f32; 4] = [0.5, 0.0, 1.0, 1.0];

/// A quest marker's colour (`DrawQuestMarkerOnWorldMap`):
/// GWToolbox's `0x80FFFFFF` for another quest and white for the active one,
/// or the tint with the overlays on; a tint of alpha 0 draws white.
/// `WorldMapWidget.cpp` 684-687 (`color = active ? 0 : 0x80FFFFFF`, then
/// `GetQuestColor` with the overlays) and 701 / 729 (`color & IM_COL32_A_MASK ?
/// color : IM_COL32_WHITE`). The minimap's symbols skip an alpha-0 quest instead
/// (`eden_client::maps::compass::symbols`): GWToolbox's two maps differ, and Eden
/// follows each.
pub fn quest_tint(prefs: PanelPrefs, active: bool) -> [u8; 4] {
    let argb = match (prefs.quest_colours, active) {
        (true, true) => prefs.active_colour,
        (true, false) => prefs.other_colour,
        (false, true) => 0,
        (false, false) => 0x80FF_FFFF,
    };
    let [a, r, g, b] = argb.to_be_bytes();
    if a == 0 { [0xff; 4] } else { [r, g, b, a] }
}

/// `IsHighlightableLockedArea`'s type test: a city,
/// cooperative or elite mission, mission outpost or outpost, not the Gate
/// of Anguish elite mission (GWCA `MapID` 451).
pub const fn highlightable_kind(mission: u32, kind: u32) -> bool {
    use eden_client::completion::data::region_type as t;
    /// GWCA `MapID::Gate_of_Anguish_elite_mission`.
    const GATE_OF_ANGUISH_ELITE: u32 = 451;
    matches!(
        kind,
        t::CITY | t::COOPERATIVE_MISSION | t::ELITE_MISSION | t::MISSION_OUTPOST | t::OUTPOST
    ) && mission != GATE_OF_ANGUISH_ELITE
}

/// GWToolbox's `IsPreSearing(m)` over the exe's names.
fn pre_searing(names: &MissionNames, mission: u32) -> bool {
    use eden_client::completion::data::{PRESEARING_DUNGEONS, REGION_PRESEARING};
    PRESEARING_DUNGEONS.contains(&mission)
        || u16::try_from(mission)
            .ok()
            .and_then(|m| names.region(m))
            .is_some_and(|r| r == REGION_PRESEARING)
}

impl WorldMapHost {
    /// The quest markers and arrows, and the active
    /// quest's point (the map view's quest point on the world map).
    pub(super) fn draw_quest_points(
        &self,
        open: &Open,
        res: &mut Resources,
        tables: &MapTables,
        draw: &mut WorldMapDraw,
    ) {
        // The texture's left half is the marker, its right
        // half the arrow (GWToolbox's `CalculateUVCoords(0.5, 1.0)`).
        let mut quest_sprite = |wm: WorldMapPos, uv: [f32; 4], angle: f32, colour: [u8; 4]| {
            let at = open.view.world_to_frame(wm)?;
            let east = open.view.world_to_frame(WorldMapPos {
                x: wm.x + 1.0,
                y: wm.y,
            })?;
            let per_unit = (east[0] - at[0]).hypot(east[1] - at[1]);
            let (texture, _) = res.image(eden_client::maps::mission_map::layers::QUEST_TEXTURE)?;
            Some(eden_ui::game::world_map::MapSprite {
                texture,
                at,
                side: eden_client::maps::mission_map::layers::QUEST_SIDE * per_unit,
                angle,
                uv,
                colour,
            })
        };
        // "Show quest markers for all quests"
        // (`DrawQuestMarkerOnWorldMap` per log quest): on its zone a marker
        // at its point; elsewhere an arrow at its point turned away from the
        // player and a marker on `mapTo`'s tag (also on its own zone while
        // zoomed out); `mapTo` on the continent shown only.
        let world_shown = tables.zone(open.mission).map(|z| z.world);
        let player_frame = self.quest_player.and_then(|p| open.view.world_to_frame(p));
        let zoomed_out = open.view.state() == ViewState::ZoomedOut;
        let other = quest_tint(self.panel_prefs, false);
        for q in &self.other_quests {
            if tables.zone(q.map_to).map(|z| z.world) != world_shown {
                continue;
            }
            if let Some(wm) = q.at {
                let arrow = (!q.here)
                    .then(|| {
                        let at = open.view.world_to_frame(wm)?;
                        let [px, py] = player_frame?;
                        Some((at[1] - py).atan2(at[0] - px))
                    })
                    .flatten();
                let (uv, angle) = match (q.here, arrow) {
                    (true, _) => (MARKER_UV, -self.quest_angle),
                    (false, Some(angle)) => (ARROW_UV, angle),
                    (false, None) => (ARROW_UV, 0.0),
                };
                draw.sprites.extend(quest_sprite(wm, uv, angle, other));
            }
            if !q.here || zoomed_out {
                let tag = mission_icon_position(&tables.zones, q.map_to, self.mission_map);
                draw.sprites.extend(
                    tag.and_then(|wm| quest_sprite(wm, MARKER_UV, -self.quest_angle, other)),
                );
            }
        }
        // The active quest's point, tinted with the overlays on.
        let [r, g, b, a] = quest_tint(self.panel_prefs, true);
        if let Some(sprite) = self.quest_point.and_then(|wm| {
            let fade = self.quest_player.map_or(0xff, |p| {
                eden_client::maps::mission_map::layers::QuestPoint::alpha(wm, p)
            });
            let alpha = u16::from(a)
                .saturating_mul(u16::from(fade))
                .checked_div(0xff)
                .and_then(|v| u8::try_from(v).ok())
                .unwrap_or(fade);
            quest_sprite(wm, MARKER_UV, -self.quest_angle, [r, g, b, alpha])
        }) {
            draw.sprites.push(sprite);
        }
    }

    /// The elite markers on this continent; the hovered
    /// one and its rect (y up).
    pub(super) fn draw_elites(
        &self,
        open: &Open,
        tree: &Tree,
        res: &mut Resources,
        tables: &MapTables,
        hover: Option<[f32; 2]>,
        draw: &mut WorldMapDraw,
    ) -> (Option<super::super::elites::EliteHover>, Option<[f32; 4]>) {
        // GWToolbox's `DrawBossLocationOnWorldMap` — a
        // skill icon at each location on this continent; a row without
        // coordinates stacks beside its map's icon, a marker's side apart
        // (theirs adds the pixel side to world-map units; Eden offsets on
        // the frame). The last one under the pointer is the hovered one.
        let mut elite_hover = None;
        // The hovered marker's rect (y up), the tip's owner.
        let mut elite_owner: Option<[f32; 4]> = None;
        {
            use eden_client::maps::world_map::elites::{ELITE_BOSSES, icon_side};
            let marker = icon_side(open.view.blend());
            let half = marker / 2.0;
            let mut stacked = HashMap::<u16, f32>::new();
            let world_shown = tables.zone(open.mission).map(|z| z.world);
            for &(row, icon, frame) in &self.elites {
                let Some(boss) = ELITE_BOSSES.get(row) else {
                    continue;
                };
                let map = u32::from(boss.map);
                let Some(zone) = tables.zone(map).filter(|z| Some(z.world) == world_shown) else {
                    continue;
                };
                if res.image(icon).is_none() {
                    continue;
                }
                // The skill bar's icon (black, the
                // icon, the elite border), as sprites.
                let layers = eden_ui::game::skillbar::slot::skill_icon_layers(
                    Some(icon),
                    eden_ui::game::skillbar::slot::BORDER_ELITE,
                    [0xff; 4],
                    res,
                );
                // `color_elite_icons_by_profession`'s
                // 2 px rect in the profession's colour (GWToolbox's
                // the rectangle add with `(…, 2.f)`), as a square that colour under the icon,
                // 2 px out (assumed equivalent: the outer half of their line;
                // its inner half falls on the elite border).
                let frame_sprite = frame.and_then(|argb| {
                    let (texture, uv, _) = layers.first().copied().flatten()?;
                    let [a, r, g, b] = argb.to_be_bytes();
                    Some((texture, uv, [r, g, b, a]))
                });
                let frame_px = 4.0 / tree.scale().px_per_unit.max(f32::EPSILON);
                let mut put = |at: [f32; 2]| {
                    if let Some((texture, uv, colour)) = frame_sprite {
                        draw.elites.push(eden_ui::game::world_map::MapSprite {
                            texture,
                            at,
                            side: marker + frame_px,
                            angle: 0.0,
                            uv,
                            colour,
                        });
                    }
                    for (texture, uv, colour) in layers.into_iter().flatten() {
                        // Their own cached layer.
                        draw.elites.push(eden_ui::game::world_map::MapSprite {
                            texture,
                            at,
                            side: marker,
                            angle: 0.0,
                            uv,
                            colour,
                        });
                    }
                    if hover.is_some_and(|p| {
                        (p[0] - at[0]).abs() <= half && (p[1] - at[1]).abs() <= half
                    }) {
                        elite_owner =
                            Some([at[0] - half, at[1] - half, at[0] + half, at[1] + half]);
                        elite_hover = Some(super::super::elites::EliteHover {
                            row,
                            map_name: u16::try_from(map).ok().and_then(|m| open.names.name_id(m)),
                            kind: zone.kind,
                        });
                    }
                };
                if boss.coords.is_empty() {
                    let slot = stacked.entry(boss.map).or_insert(0.0);
                    if let Some([x, y]) =
                        mission_icon_position(&tables.zones, map, self.mission_map)
                            .and_then(|p| open.view.world_to_frame(p))
                    {
                        put([marker.mul_add(*slot - 2.0, x), y]);
                    }
                    *slot += 1.0;
                } else {
                    for &[x, y] in boss.coords {
                        if let Some(at) = open.view.world_to_frame(WorldMapPos { x, y }) {
                            put(at);
                        }
                    }
                }
            }
        }
        (elite_hover, elite_owner)
    }

    /// "Highlight locked areas" on the drawn tags.
    #[expect(clippy::many_single_char_names, reason = "the colour's a, r, g, b")]
    pub(super) fn draw_locked_areas(
        &self,
        open: &Open,
        tables: &MapTables,
        draw: &mut WorldMapDraw,
    ) {
        // "Highlight locked areas"
        // (`DrawLockedAreaHighlights`, under "Show all areas"): a disc of
        // radius 8 on each drawn outpost, city or mission tag this character
        // has not unlocked (the real bits), pre-Searing's only in
        // pre-Searing, no festival outpost, one per name.
        let prefs = self.panel_prefs;
        let [a, r, g, b] = prefs.locked_colour.to_be_bytes();
        if self.show_all && prefs.highlight_locked && a != 0 {
            use eden_client::completion::data::FESTIVAL_OUTPOSTS;
            let pre = pre_searing(&open.names, open.mission);
            let mut named = std::collections::HashSet::new();
            for t in &open.tags {
                let m = t.mission;
                let locked = !usize::try_from(m)
                    .ok()
                    .and_then(|i| self.unlocked.get(i).copied())
                    .unwrap_or(false);
                let Some(zone) = usize::try_from(m).ok().and_then(|i| tables.zones.get(i)) else {
                    continue;
                };
                let name = u16::try_from(m).ok().and_then(|m| open.names.name_id(m));
                if !locked
                    || !highlightable_kind(m, zone.kind)
                    || pre_searing(&open.names, m) != pre
                    || FESTIVAL_OUTPOSTS.contains(&m)
                    || name.is_some_and(|n| !named.insert(n))
                {
                    continue;
                }
                draw.discs.push(eden_ui::game::world_map::MapDisc {
                    at: tag_icon(t.frame),
                    radius: LOCKED_DISC_RADIUS,
                    colour: [r, g, b, a],
                });
            }
        }
    }

    /// The hovered tag's tip, else the hovered elite marker's.
    pub(super) fn draw_tips(
        &self,
        open: &Open,
        pointer: Option<[f32; 2]>,
        size: [f32; 2],
        (elite_hover, elite_owner): (Option<super::super::elites::EliteHover>, Option<[f32; 4]>),
        draw: &mut WorldMapDraw,
    ) {
        let up = |p: [f32; 2]| [p[0], size[1] - p[1]];
        // The hovered icon's tip at the default placement on the icon
        // (`TagDraw`'s table).
        if let Some(p) = pointer
            && let Some(tag) = hit_tag(&open.tags, up(p))
            && let Some(name) = tag.tip
        {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a frame position in whole units"
            )]
            let at = [p[0].round() as i32, p[1].round() as i32];
            let [x0, y0, x1, y1] = tag.frame;
            draw.tip = Some(eden_ui::game::world_map::MapTip {
                at,
                key: eden_client::ui_strings::StringKey::Id(name),
                more: [None; 2],
                // y up → top-down.
                owner: Some(eden_ui::game::Rect::new(x0, size[1] - y1, x1 - x0, y1 - y0)),
                profession: None,
            });
        }
        // The hovered marker's `BossInfo`; a tag's own
        // tip wins. Placed on the marker as the tip
        // places every tip on its owner (`TipPlacement::default`, as the
        // tags' tip above), not 32 units off the pointer.
        if draw.tip.is_none()
            && let Some(p) = pointer
            && let Some((row, [Some(key), second, third])) = self
                .elite_tip
                .filter(|&(row, _)| elite_hover.is_some_and(|h| h.row == row))
        {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a frame position in whole units"
            )]
            let at = [p[0].round() as i32, p[1].round() as i32];
            draw.tip = Some(eden_ui::game::world_map::MapTip {
                at,
                key,
                more: [second, third],
                // y up → top-down.
                owner: elite_owner.map(|[x0, y0, x1, y1]| {
                    eden_ui::game::Rect::new(x0, size[1] - y1, x1 - x0, y1 - y0)
                }),
                // The boss's profession icon in
                // front, with the profession colours on (GWToolbox
                // `color_elite_icons_by_profession`).
                profession: super::super::elites::tip_profession(row, self.elite_settings),
            });
        }
    }
}
