//! The location tags as quads and labels: their layers (blinks, tints,
//! the capture emblems, the art cross-fade) and the press hit-test.

use std::collections::HashMap;

use eden_client::maps::world_map::art_fade::ArtFades;
use eden_client::maps::world_map::draw::TagDraw;
use eden_client::maps::world_map::icons::ImageToken;
#[cfg(any(test, feature = "test-support"))]
use eden_client::maps::world_map::icons::MissionBits;
#[cfg(any(test, feature = "test-support"))]
use eden_client::maps::world_map::tables::MapTables;
#[cfg(any(test, feature = "test-support"))]
use eden_client::maps::world_map::{TagContext, WorldMapView};
use eden_ui::game::world_map::{MapLabel, MapQuad};
use eden_ui::game::{Blend, Resources, TextureRef};

/// The instance type offline (`super::super::MISSION_MAP`): the shot's.
#[cfg(any(test, feature = "test-support"))]
const MISSION_MAP: u32 = super::super::MISSION_MAP;

/// The tags' name labels at the tags' fade `alpha`: each at its tag's
/// centre, with the icon's native size when the tag has an icon.
pub(super) fn tag_labels(tags: &[TagDraw], alpha: f32) -> Vec<MapLabel> {
    tags.iter()
        .filter_map(|t| {
            let l = t.label?;
            let [x0, y0, x1, y1] = t.frame;
            Some(MapLabel {
                at: [f32::midpoint(x0, x1), f32::midpoint(y0, y1)],
                icon: (!t.layers.is_empty()).then_some([x1 - x0, y1 - y0]),
                name: l.name,
                style: l.style,
                green: l.green,
                alpha,
            })
        })
        .collect()
}

/// The location tags' layers as quads (bottom layer first, tags in creation
/// order) and their labels, for a press at no point and no blink, with the
/// page's tag flags (`ctx`) and the hard mode (`hard`): the shot's
/// helper.
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::too_many_arguments, reason = "a tag's quad inputs")]
pub fn tag_quads(
    view: &WorldMapView,
    tables: &MapTables,
    res: &mut Resources,
    bits: &MissionBits,
    hard: bool,
    ctx: &TagContext<'_>,
    alpha: f32,
    captures: &eden_client::maps::world_map::capture::CaptureTable,
) -> (Vec<MapQuad>, Vec<MapLabel>) {
    let names = eden_base::game_tables::exe_tables().0;
    let draws = view.tag_draws(
        &tables.zones,
        bits,
        MISSION_MAP,
        None,
        hard,
        ctx,
        &|m| names.name_id(u16::try_from(m).ok()?),
        &|m| tables.controlling_faction(m, captures.boundary()),
    );
    let (quads, _) = layer_quads(
        &draws,
        res,
        &mut HashMap::new(),
        alpha,
        &ArtFades::default(),
        (|_| 1.0, false),
        &|m| capture_emblem_file(captures, m),
    );
    (quads, tag_labels(&draws, alpha))
}

/// A tag's icon point: the centre of its frame (`[x0, y0, x1, y1]`, y up).
pub(super) fn tag_icon(frame: [f32; 4]) -> [f32; 2] {
    [
        f32::midpoint(frame[0], frame[2]),
        f32::midpoint(frame[1], frame[3]),
    ]
}

/// The topmost enabled, hittable tag whose icon is under `p` (frame units,
/// y up): the last created. A tag without an icon takes no press (its label
/// is a mouse-off text control); nor does a marker in overview style
/// (`TagDraw::hittable`), so the press zooms the map in.
pub(super) fn hit_tag(tags: &[TagDraw], p: [f32; 2]) -> Option<&TagDraw> {
    tags.iter().rev().find(|t| {
        t.enabled
            && t.hittable
            && !t.layers.is_empty()
            && (t.frame[0]..t.frame[2]).contains(&p[0])
            && (t.frame[1]..t.frame[3]).contains(&p[1])
    })
}

/// The tags' layers as quads at the tags' fade `alpha`; a blinking layer
/// also at `blink(mission)`; a tinted layer (the Cantha fill) through the
/// colour-shifted copy of its sheet, op 7. The hard-mode layers (the 50–55
/// set, vanquish list 49) come from the tag pass with
/// [`super::WorldMapHost::hard`].
///
/// With `split`, the blinking layers come back apart (second),
/// drawn each frame over the cached rest.
#[allow(
    clippy::too_many_arguments,
    reason = "the tags' draw inputs and the capture emblems"
)]
pub(super) fn layer_quads(
    tags: &[TagDraw],
    res: &mut Resources,
    tinted: &mut HashMap<(u32, u8), TextureRef>,
    alpha: f32,
    fades: &ArtFades,
    (blink, split): (impl Fn(u32) -> f32, bool),
    emblem: &dyn Fn(u32) -> Option<u32>,
) -> (Vec<MapQuad>, Vec<MapQuad>) {
    let (mut out, mut blinks) = (Vec::new(), Vec::new());
    for tag in tags {
        // A cross-fade (OURS): the old art under the new.
        let old = fades.old_layers(tag.mission);
        let k = fades.new_factor(tag.mission);
        let layers = old
            .iter()
            .flat_map(|(old, k)| old.iter().map(move |l| (l, *k)))
            .chain(tag.layers.iter().map(|l| (l, k)));
        for (layer, k) in layers {
            let a = alpha * k * layer_blink(layer, tag.mission, &blink);
            let to = if split && layer.blink {
                &mut blinks
            } else {
                &mut out
            };
            to.extend(layer_quad(tag, layer, a, res, tinted, emblem));
        }
    }
    (out, blinks)
}

/// A held town's alliance emblem, its file the guild emblem file of
/// the capture, as `eden_client::maps::world_map::capture::emblem_image` builds
/// it. Cached in `tinted` under `0x80 | hovered` (the colour ids stop at 7).
fn emblem_texture(
    res: &mut Resources,
    tinted: &mut HashMap<(u32, u8), TextureRef>,
    file: u32,
    frame: u32,
) -> Option<TextureRef> {
    let hovered = frame == 1;
    let key = (file, 0x80 | u8::from(hovered));
    if let Some(t) = tinted.get(&key) {
        return Some(*t);
    }
    let image = res.pixels(file)?;
    let upright = eden_client::maps::world_map::capture::emblem_image(
        eden_client::tabard::EmblemImage {
            width: image.width,
            height: image.height,
            pixels: image.rgba.to_vec(),
        },
        hovered,
    );
    let t = res.register(
        [upright.width, upright.height],
        std::sync::Arc::from(upright.pixels),
    );
    tinted.insert(key, t);
    Some(t)
}

/// The guild emblem file of `mission`'s capture entry; `None` without one (or a
/// file id 0).
pub fn capture_emblem_file(
    captures: &eden_client::maps::world_map::capture::CaptureTable,
    mission: u32,
) -> Option<u32> {
    let emblem = captures.get(mission)?.emblem;
    eden_client::tabard::emblem_file_ids()
        .get(usize::from(emblem))
        .copied()
        .filter(|&f| f != 0)
}

/// A blinking layer's opacity factor; 1 for any other.
fn layer_blink(layer: &ImageToken, mission: u32, blink: &impl Fn(u32) -> f32) -> f32 {
    if layer.blink { blink(mission) } else { 1.0 }
}

/// One layer of `tag` at opacity `a`: its image-list frame, or the error
/// token's solid square (`ImageToken::solid`); `None` while its art is
/// missing.
fn layer_quad(
    tag: &TagDraw,
    layer: &ImageToken,
    a: f32,
    res: &mut Resources,
    tinted: &mut HashMap<(u32, u8), TextureRef>,
    emblem: &dyn Fn(u32) -> Option<u32>,
) -> Option<MapQuad> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..=255"
    )]
    let byte = |a: f32| (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    if let Some([r, g, b, sa]) = layer.solid() {
        return Some(MapQuad {
            texture: res.white(),
            frame: tag.layer_rect(layer),
            uv: [0.0, 0.0, 1.0, 1.0],
            colour: [r, g, b, byte(a * f32::from(sa) / 255.0)],
            fog: None,
            blend: Blend::Alpha,
        });
    }
    // The capture's emblem (kind 1), nothing without a capture.
    if layer.list == eden_client::maps::world_map::icons::EMBLEM_LIST {
        let file = emblem(tag.mission)?;
        return Some(MapQuad {
            texture: emblem_texture(res, tinted, file, layer.frame)?,
            frame: tag.layer_rect(layer),
            uv: [0.0, 0.0, 1.0, 1.0],
            colour: [0xff, 0xff, 0xff, byte(a)],
            fog: None,
            blend: Blend::Alpha,
        });
    }
    let list = layer.image()?;
    let texture = match layer.tint {
        Some(colour) => super::super::mission::marker_texture(res, tinted, list.file, colour),
        None => res.image(list.file).map(|(t, _)| t),
    }?;
    Some(MapQuad {
        texture,
        frame: tag.layer_rect(layer),
        uv: layer.uv(),
        colour: [0xff, 0xff, 0xff, byte(a)],
        fog: None,
        blend: if layer.tint.is_none() && list.op == ADD_OP {
            Blend::AddAlpha
        } else {
            Blend::Alpha
        },
    })
}

/// texture op 4.
const ADD_OP: u32 = 4;
