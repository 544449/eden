//! The map mods on the world map: the pathing map and the Vanquish layer
//! placed in the current zone, the quest path's lines with the route's
//! status line, and the Cartographer's layer.

use std::sync::Arc;

use eden_client::maps::overlay::{self as mods, OverlayPrim, SurfaceLine};
use eden_client::maps::pathing_overlay::PathingOverlay;
use eden_client::maps::pathing_overlay::draw::{self as pmap, ConvexClip, DrawStyle, PathingDraw};
use eden_client::maps::world_map::{Rect4f, Rect4u, WorldMapPos, WorldMapView};
use eden_client::ui_strings::StringKey;
use eden_ui::game::TextureRef;
use eden_ui::game::world_map::MapPathing;

/// [`super::WorldMapHost::pathing_projected`]: the pathing map in the zone's
/// world-map units, from its rect corner, under what it was projected from
/// (the overlay's map and size, the zone rect, the map rect). A pan or zoom
/// only places it again.
#[derive(Debug)]
pub struct WorldPathing {
    key: ([u32; 2], Rect4u, [u32; 4], u64),
    draw: Option<std::sync::Arc<PathingDraw>>,
}

/// GWToolbox's map shadow, game units (its mission map's 180), toward the
/// map's south.
const PATHING_SHADOW_GAME: f32 = 180.0;

/// The pathing map of the current zone on the world map, world-map units
/// from the zone rect's corner `(x0, y0)`: game points through the zone's
/// rect (the world-map position), drawn whole: it runs past the zone rect,
/// clipped only by the view. `None` for a zone
/// with both rects zero (no place on the world map) or
/// an overlay with no trapezoids.
pub fn pathing_on_world(
    zone: Rect4u,
    map_rect: Rect4f,
    overlay: &PathingOverlay,
    style: DrawStyle<'_>,
) -> Option<PathingDraw> {
    if !(zone.x1 > zone.x0 && zone.y1 > zone.y0) {
        return None;
    }
    #[allow(clippy::cast_precision_loss, reason = "world-map units")]
    let (x0, y0) = (zone.x0 as f32, zone.y0 as f32);
    let local = |p: [f32; 2]| mods::game_to_world(zone, map_rect, p).map(|m| [m.x - x0, m.y - y0]);
    let o = local([0.0, 0.0])?;
    let south = local([0.0, -PATHING_SHADOW_GAME])?;
    let project = |p: [f32; 2]| local(p).unwrap_or(o);
    // The map runs past the zone rect, clipped only by
    // the world map's view.
    let clip = ConvexClip::default();
    Some(pmap::draw(
        overlay,
        overlay.bounds?,
        &project,
        &clip,
        [south[0] - o[0], south[1] - o[1]],
        style,
    ))
}

/// The current zone's pathing map placed on the view: projected again only
/// when the overlay, the zone or the map rect changed; a pan or zoom moves
/// [`MapPathing`]'s placement only.
pub fn place_pathing(
    cache: &mut Option<WorldPathing>,
    overlay: Option<&PathingOverlay>,
    (style, generation, ramp): (DrawStyle<'_>, u64, Option<TextureRef>),
    view: &WorldMapView,
    map_rect: Rect4f,
) -> Option<MapPathing> {
    let Some(overlay) = overlay else {
        *cache = None;
        return None;
    };
    let zone = view.zone_rect();
    let key = (
        [
            overlay.map,
            u32::try_from(overlay.stats.trapezoids).unwrap_or(u32::MAX),
        ],
        zone,
        [map_rect.x0, map_rect.y0, map_rect.x1, map_rect.y1].map(f32::to_bits),
        generation,
    );
    if cache.as_ref().is_none_or(|c| c.key != key) {
        let draw = pathing_on_world(zone, map_rect, overlay, style).map(std::sync::Arc::new);
        *cache = Some(WorldPathing { key, draw });
    }
    let draw = cache.as_ref()?.draw.clone()?;
    #[allow(clippy::cast_precision_loss, reason = "world-map units")]
    let corner = WorldMapPos {
        x: zone.x0 as f32,
        y: zone.y0 as f32,
    };
    let f0 = view.world_to_frame(corner)?;
    let f1 = view.world_to_frame(WorldMapPos {
        x: corner.x + 1.0,
        y: corner.y + 1.0,
    })?;
    Some(MapPathing {
        draw,
        scale: [f1[0] - f0[0], f1[1] - f0[1]],
        offset: f0,
        ramp,
    })
}

/// The Vanquish static layer `d` on the world map through `to_wm`: the
/// walkable border and the explored frontier only, **no shading** - neither
/// the inaccessible frame round the grid nor the grid image's inaccessible,
/// blocked and fog texels (GWToolbox's `VanquishMapOverlayWidget` draws its
/// shading on the mission map alone, `OnMissionMapDraw`, and none on the world
/// map).
pub(super) fn vanquish_on_world(
    d: &PathingDraw,
    to_wm: &dyn Fn([f32; 2]) -> [f32; 2],
) -> PathingDraw {
    let mut lines = d.clone();
    lines.fill.clear();
    lines.fill_rgba.clear();
    lines.ground_len = 0;
    lines.ground_uv.clear();
    eden_client::maps::vanquish_overlay::draw::projected(&lines, to_wm)
}

/// [`place_vanquish`]'s cache: the source layer it was projected from (held,
/// so its address cannot be reused by a later layer), the zone and the map
/// rect, and the projection.
pub type VanquishProjected = (Arc<PathingDraw>, Rect4u, [u32; 4], Arc<PathingDraw>);

/// Whether `cache` holds the projection of `source` for `zone` and `rect`.
pub(super) fn vanquish_cached(
    cache: Option<&VanquishProjected>,
    source: &Arc<PathingDraw>,
    zone: Rect4u,
    rect: [u32; 4],
) -> bool {
    cache.is_some_and(|(held, z, r, _)| Arc::ptr_eq(held, source) && *z == zone && *r == rect)
}

/// The Vanquish overlay on the world map (the current zone): its
/// static layer projected into the zone's world-map units once per layer,
/// zone and map rect, and placed like the pathing map; the markers in frame
/// units.
pub fn place_vanquish(
    cache: &mut Option<VanquishProjected>,
    v: &super::super::vanquish::WorldVanquish,
    view: &WorldMapView,
    map_rect: Rect4f,
) -> (Option<MapPathing>, Option<MapPathing>) {
    let zone = view.zone_rect();
    if !(zone.x1 > zone.x0 && zone.y1 > zone.y0) {
        return (None, None);
    }
    #[allow(clippy::cast_precision_loss, reason = "world-map units")]
    let corner = WorldMapPos {
        x: zone.x0 as f32,
        y: zone.y0 as f32,
    };
    let to_wm = |p: [f32; 2]| {
        mods::game_to_world(zone, map_rect, p)
            .map_or([0.0, 0.0], |m| [m.x - corner.x, m.y - corner.y])
    };
    let rect = [map_rect.x0, map_rect.y0, map_rect.x1, map_rect.y1].map(f32::to_bits);
    if !vanquish_cached(cache.as_ref(), &v.static_draw, zone, rect) {
        let wm = vanquish_on_world(&v.static_draw, &to_wm);
        *cache = Some((Arc::clone(&v.static_draw), zone, rect, Arc::new(wm)));
    }
    let (Some(f0), Some(f1)) = (
        view.world_to_frame(corner),
        view.world_to_frame(WorldMapPos {
            x: corner.x + 1.0,
            y: corner.y + 1.0,
        }),
    ) else {
        return (None, None);
    };
    let fixed = cache.as_ref().map(|(_, _, _, wm)| MapPathing {
        draw: Arc::clone(wm),
        scale: [f1[0] - f0[0], f1[1] - f0[1]],
        offset: f0,
        ramp: None,
    });
    let to_frame = |p: [f32; 2]| {
        let [x, y] = to_wm(p);
        [f0[0] + x * (f1[0] - f0[0]), f0[1] + y * (f1[1] - f0[1])]
    };
    let live = eden_client::maps::vanquish_overlay::draw::markers(
        &v.tracker, &to_frame, v.player, &v.colours, 1.0,
    );
    (
        fixed,
        Some(MapPathing {
            draw: Arc::new(live),
            scale: [1.0, 1.0],
            offset: [0.0, 0.0],
            ramp: None,
        }),
    )
}

/// [`super::WorldMapHost::carto_projected`].
#[derive(Debug)]
pub(super) struct CartoProjected {
    key: (
        super::super::carto::CartoDraw,
        eden_client::maps::world_map::Rect4f,
        [f32; 2],
    ),
    quads: eden_ui::game::world_map::SharedQuads,
    points: Vec<eden_ui::game::world_map::MapSprite>,
}

/// GWToolbox's "Calculating path..." (`WorldMapWidget.cpp:1290-1296`) while
/// a cross-map route is in flight.
pub const fn routing_status(routing: bool) -> Option<StringKey> {
    if routing {
        Some(StringKey::Eden {
            text: eden_client::eden_text::EdenText::WorldMapCalculating,
            num: None,
        })
    } else {
        None
    }
}

/// The map-mod lines on the world map, frame-local y up: game points
/// through the zone's rect (the world-map position), then world to frame;
/// none on a degenerate zone rect, nor a line outside the frame.
pub fn mod_lines(view: &WorldMapView, map_rect: Rect4f, prims: &[OverlayPrim]) -> Vec<SurfaceLine> {
    if prims.is_empty() {
        return Vec::new();
    }
    let zone = view.zone_rect();
    let world = |w| view.world_to_frame(w);
    let game = |p: [f32; 2]| world(mods::game_to_world(zone, map_rect, p)?);
    mods::on_frame_within(prims, &game, &world, view.frame_size())
}

/// The Cartographer's layer. Projected
/// again only when it or the view moved; a cached layer of its own (the
/// continent's fog: thousands of quads).
pub(super) fn project_carto(
    carto: &super::super::carto::CartoDraw,
    projected: &mut Option<CartoProjected>,
    view: &WorldMapView,
) -> (
    eden_ui::game::world_map::SharedQuads,
    Vec<eden_ui::game::world_map::MapSprite>,
) {
    let key = (carto.clone(), view.view_rect(), view.frame_size());
    if projected.as_ref().is_none_or(|p| p.key != key) {
        let (quads, points) = carto.quads(&|wm| {
            view.world_to_frame(eden_client::maps::world_map::WorldMapPos { x: wm[0], y: wm[1] })
        });
        *projected = Some(CartoProjected {
            key,
            quads: eden_ui::game::world_map::SharedQuads(quads.into()),
            points,
        });
    }
    projected
        .as_ref()
        .map_or_default(|p| (p.quads.clone(), p.points.clone()))
}

/// The map-mod fills on the world map (the playbooks' filled drawings),
/// placed as [`mod_lines`] places a line.
pub fn mod_fills(
    view: &WorldMapView,
    map_rect: Rect4f,
    prims: &[OverlayPrim],
) -> Vec<eden_ui::game::world_map::MapMesh> {
    if prims.is_empty() {
        return Vec::new();
    }
    let zone = view.zone_rect();
    let game = |p: [f32; 2]| view.world_to_frame(mods::game_to_world(zone, map_rect, p)?);
    super::super::mission::fill_meshes(mods::fills_on_frame(prims, &game))
}
