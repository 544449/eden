//! The world map's picture: the tiles with their fog and fades, the
//! player icon, the overlay models and the Cantha frontier strips.

use eden_client::maps::cartography::Cartography;
use eden_client::maps::clouds::OverlayBlend;
use eden_client::maps::world_map::WorldMapView;
use eden_client::maps::world_map::draw::TileLayer;
use eden_client::maps::world_map::tables::MapTables;
use eden_ui::game::world_map::{ICON_TEXTURE, MapIcon, MapQuad, WorldMapDraw};
use eden_ui::game::{Blend, Resources};

/// The frontier's cached control points and
/// strips.
pub type Frontier = Option<(
    Vec<eden_client::maps::world_map::frontier::ControlPoint>,
    std::sync::Arc<[eden_client::maps::world_map::frontier::Strip]>,
)>;

/// The frontier strips for the current control
/// points (the map's controlling faction with the capture `boundary`); rebuilt
/// only when the points changed.
pub fn frontier_strips(
    cache: &mut Frontier,
    tables: &MapTables,
    boundary: Option<u32>,
) -> std::sync::Arc<[eden_client::maps::world_map::frontier::Strip]> {
    use eden_client::maps::world_map::frontier;
    let points =
        frontier::control_points(&tables.zones, &|m| tables.controlling_faction(m, boundary));
    if cache.as_ref().is_none_or(|(p, _)| *p != points) {
        let strips = frontier::strips(&points).into();
        *cache = Some((points, strips));
    }
    cache.as_ref().map_or_else(
        || std::sync::Arc::from([]),
        |(_, s)| std::sync::Arc::clone(s),
    )
}

/// The world map's frontier models,
/// placed in the view's frame; none off Cantha.
pub fn world_strips(
    view: &WorldMapView,
    cache: &mut Frontier,
    tables: &MapTables,
    boundary: Option<u32>,
    res: &mut Resources,
) -> Vec<eden_ui::game::world_map::MapStrip> {
    if !view.shows_frontier() {
        return Vec::new();
    }
    let strips = frontier_strips(cache, tables, boundary);
    map_strips(&strips, res, |wm| view.world_to_frame(wm))
}

/// The strips placed in a map frame, each with its
/// region's texture (`frontier::STRIP_FILES`); a strip whose art is missing
/// or that does not place is left out.
pub fn map_strips(
    strips: &[eden_client::maps::world_map::frontier::Strip],
    res: &mut Resources,
    to_frame: impl Fn(eden_client::maps::world_map::WorldMapPos) -> Option<[f32; 2]>,
) -> Vec<eden_ui::game::world_map::MapStrip> {
    use eden_client::maps::world_map::frontier::{STRIP_FILES, frame_strip};
    strips
        .iter()
        .filter_map(|s| {
            let file = *STRIP_FILES.get(usize::try_from(s.region).ok()?)?;
            let (texture, _) = res.image(file)?;
            let f = frame_strip(s, &to_frame)?;
            Some(eden_ui::game::world_map::MapStrip {
                texture,
                positions: f.positions,
                uv: f.uv,
                alpha: f.alpha,
                indices: f.indices,
            })
        })
        .collect()
}

/// The overlay models (`eden_client::maps::clouds`: detail, cloud
/// shadow, clouds) as quads, `time` the view's seconds. The client colours an
/// op-15 model `(b, b, b, b)`, `b` its strength, and an op-7 one white at alpha
/// `b`.
pub fn overlay(
    view: &WorldMapView,
    tables: &MapTables,
    res: &mut Resources,
    time: f32,
    mut loader: Option<&mut super::super::tiles::TileLoader>,
) -> Vec<MapQuad> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..=255"
    )]
    let byte = |a: f32| (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    view.overlay_quads(tables, time)
        .into_iter()
        .filter_map(|q| {
            let b = byte(q.strength);
            let (colour, blend) = match q.blend {
                OverlayBlend::Alpha => ([0xff, 0xff, 0xff, b], Blend::Alpha),
                OverlayBlend::Darken => ([b; 4], Blend::Darken),
            };
            // The detail, shadow and cloud art through the
            // tile thread too (a read is skipped until it lands).
            if loader.as_deref_mut().is_some_and(|l| !l.ready(res, q.file)) {
                return None;
            }
            Some(MapQuad {
                texture: res.image(q.file)?.0,
                frame: q.frame,
                uv: q.uv,
                colour,
                fog: None,
                blend,
            })
        })
        .collect()
}

/// Asks the tile thread for the detail chunks one
/// cell around the visible ones (`tiles`), so a pan finds them read.
fn prefetch_ring(
    loader: &mut super::super::tiles::TileLoader,
    res: &Resources,
    tables: &MapTables,
    view: &WorldMapView,
    tiles: &[eden_client::maps::world_map::draw::TileQuad],
) {
    let side = eden_client::maps::world_map::draw::CHUNK_SIDE;
    #[allow(clippy::cast_precision_loss, reason = "512")]
    let side_f = side as f32;
    let mut cells = std::collections::BTreeSet::new();
    for q in tiles.iter().filter(|q| q.layer == TileLayer::Detail) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a chunk index of a non-negative world-map coordinate"
        )]
        let [x, y] = [(q.wm[0] / side_f) as u32, (q.wm[1] / side_f) as u32];
        for dy in 0..3_u32 {
            for dx in 0..3_u32 {
                let back = |v: u32, d: u32| v.checked_add(d).and_then(|v| v.checked_sub(1));
                if let (Some(cx), Some(cy)) = (back(x, dx), back(y, dy)) {
                    cells.insert([cx, cy]);
                }
            }
        }
    }
    for cell in cells {
        if let Some(file) = tables.chunk_file(view.world(), cell) {
            loader.ask(res, file);
        }
    }
}

/// The view's tiles and icon as the frame draws them; `fades`: each detail
/// chunk's fade-in (`None`: drawn at once, a shot); `cache`:
/// the tile thread and the fog grids (`None`: read here, a shot).
pub fn picture(
    view: &WorldMapView,
    tables: &MapTables,
    res: &mut Resources,
    icon_alpha: f32,
    fog: Option<&Cartography>,
    mut fades: Option<&mut eden_client::maps::world_map::draw::ChunkFades>,
    mut cache: Option<&mut super::super::tiles::TileCache>,
) -> WorldMapDraw {
    let byte = |a: f32| {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "floor of 0..=255"
        )]
        let b = (a.clamp(0.0, 1.0) * 255.0).floor() as u8;
        b
    };
    let tiles = view.tile_quads(tables);
    if let Some(c) = cache.as_deref_mut() {
        c.loader.land(res);
    }
    let quads = tiles
        .iter()
        .filter_map(|&q| {
            let texture = match q.file {
                // A tile still on the tile thread is skipped
                // (the coarser layer under it shows).
                Some(file)
                    if cache
                        .as_deref_mut()
                        .is_some_and(|c| !c.loader.ready(res, file)) =>
                {
                    return None;
                }
                Some(file) => res.image(file)?.0,
                None => res.white(),
            };
            // A chunk fades in once its texture is there.
            let k = eden_client::maps::world_map::draw::ChunkFades::chunk_of(&q)
                .zip(fades.as_deref_mut())
                .map_or(1.0, |(chunk, f)| f.factor(chunk));
            let mut colour = match q.file {
                Some(_) => [0xff, 0xff, 0xff, byte(q.alpha * k)],
                None => [0, 0, 0, byte(q.alpha * k)],
            };
            // The parchment is never fogged; the satellite and the chunks are.
            let fog = (q.layer != TileLayer::Parchment)
                .then(|| match cache.as_deref_mut() {
                    Some(c) => c.fog.grid(fog, q.wm),
                    None => super::super::fog_grid(fog, q.wm),
                })
                .flatten();
            // A grid of one alpha is the plain quad at
            // that alpha (the control's per-vertex `a · f / 255`, so
            // pixel-equal), four vertices instead of the grid's.
            let fog = match fog {
                Some(g) if cache.is_some() && g.alpha.windows(2).all(|w| w.first() == w.last()) => {
                    let f = u16::from(g.alpha.first().copied().unwrap_or(0xff));
                    let a = u16::from(colour[3]);
                    let scaled = a.saturating_mul(f).checked_div(0xff).unwrap_or(0);
                    colour[3] = u8::try_from(scaled).unwrap_or(0xff);
                    None
                }
                other => other,
            };
            Some(MapQuad {
                texture,
                frame: q.frame,
                uv: q.uv,
                colour,
                fog,
                blend: Blend::Alpha,
            })
        })
        .collect();
    // The detail chunks one ring around the visible ones, asked of the tile
    // thread after them: it reads in the order asked.
    if let Some(c) = cache {
        prefetch_ring(&mut c.loader, res, tables, view, &tiles);
    }
    let icon = view
        .player_icon()
        .filter(|_| view.player_icon_drawn())
        .and_then(|p| {
            Some(MapIcon {
                texture: res.image(ICON_TEXTURE)?.0,
                at: p.frame_pos,
                uv: p.uv,
                alpha: icon_alpha,
            })
        });
    WorldMapDraw {
        // The tiles are the cached base layer.
        base: quads,
        icon,
        // The frontier strips (set by the frame).
        strips_at: usize::MAX,
        ..WorldMapDraw::default()
    }
}
