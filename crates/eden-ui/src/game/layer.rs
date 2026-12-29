//! A run of a control's draws kept across frames as one [`GameLayer`]. The
//! composition root renders the run into the layer's texture only when its
//! generation changes and draws one quad a frame, so a still picture of
//! thousands of draws (the world map's fogged tiles, its elite markers) costs
//! one draw and no geometry.
//!
//! **OURS.** The run is built again when its key or its place changes.
//! A run is built over its clip and a margin around it, and a
//! key that is the built one moved by a whole offset ([`LayerKey::moved_by`],
//! a pan) draws the built run moved, while the move stays inside the margin.
//! Every draw in a run must composite as "over" (op 7, [`super::Blend::Alpha`],
//! or anything over an opaque run): the target starts transparent and the
//! quad is premultiplied.

use std::cell::RefCell;
use std::sync::Arc;

use super::{DeviceRect, DrawList, GameDraw, GameLayer, Resources, TextureRef, scale};

/// The margin a run is built with around its clip, device pixels (a pan
/// that moves it less is drawn from the built run).
const MARGIN_PX: f32 = 256.0;

/// A run's key: whether a new key is the built one moved by one offset.
pub trait LayerKey: PartialEq + Clone {
    /// `Some(offset)` (frame units, y up) when `self` is `built` with every
    /// place moved by it; `None` otherwise (the default).
    fn moved_by(&self, built: &Self) -> Option<[f32; 2]> {
        let _ = built;
        None
    }
}

/// The run built last, under its key.
#[derive(Debug)]
struct Built<K> {
    key: K,
    /// The frame's device rect the run was built for.
    anchor: DeviceRect,
    rect: DeviceRect,
    tex: TextureRef,
    generation: u64,
    draws: Arc<[GameDraw]>,
    /// The run drew everything it was given (no string still pending).
    complete: bool,
    /// [`super::strings::Strings::landings`] at the build: an
    /// incomplete run is built again only once a string landed since.
    landings: u64,
    /// The textures it samples, sorted.
    textures: Vec<TextureRef>,
    /// [`Resources::layer_clock`] at its last draw.
    clock: (u64, u64),
    /// The shift it was drawn with last frame.
    shift: [f32; 2],
}

/// One cached run of a control (interior state: controls draw through `&self`).
#[derive(Debug)]
pub struct LayerCache<K> {
    built: RefCell<Option<Built<K>>>,
}

impl<K> Default for LayerCache<K> {
    fn default() -> Self {
        Self {
            built: RefCell::new(None),
        }
    }
}

impl<K: LayerKey> LayerCache<K> {
    /// Draws the run `build` makes as a layer over the current clip: built
    /// again when `key` or `anchor` (the frame's device rect) changed, or
    /// while `build` answers `false` (something it draws is not ready).
    /// `px_per_unit` turns a key's offset ([`LayerKey::moved_by`]) into
    /// device pixels.
    pub fn draw(
        &self,
        out: &mut DrawList,
        res: &mut Resources,
        (key, anchor, px_per_unit): (&K, DeviceRect, f32),
        build: impl FnOnce(&mut DrawList, &mut Resources) -> bool,
    ) {
        let clip = out.clip();
        let bias = scale::PIXEL_CENTRE_BIAS;
        let snapped = DeviceRect {
            x: clip.x - bias,
            y: clip.y - bias,
            ..clip
        }
        .snap_out();
        if snapped.w < 1.0 || snapped.h < 1.0 {
            return;
        }
        // The built area: the clip and the margin around it.
        let rect = DeviceRect {
            x: snapped.x - MARGIN_PX,
            y: snapped.y - MARGIN_PX,
            w: snapped.w + 2.0 * MARGIN_PX,
            h: snapped.h + 2.0 * MARGIN_PX,
        };
        let clock = res.layer_clock();
        let landings = res.strings().landings();
        let mut slot = self.built.borrow_mut();
        let live = |b: &Built<K>| {
            (b.complete || b.landings == landings)
                && b.clock.1 == clock.1
                && clock.0.wrapping_sub(b.clock.0) <= 1
                && b.anchor == anchor
                && b.rect == rect
        };
        // Unchanged: no shift; moved inside the margin: the shift, device px.
        let shift = slot.as_ref().filter(|b| live(b)).and_then(|b| {
            if b.key == *key {
                return Some([0.0, 0.0]);
            }
            let [du, dv] = key.moved_by(&b.key)?;
            let d = [(du * px_per_unit).round(), (-dv * px_per_unit).round()];
            // A move that stopped (the same shift as last frame) is drawn
            // again from scratch: the shift is rounded to whole pixels.
            #[allow(clippy::float_cmp, reason = "whole-pixel shifts, rounded alike")]
            let stopped = d == b.shift;
            (d[0].abs() < MARGIN_PX && d[1].abs() < MARGIN_PX && !stopped).then_some(d)
        });
        if shift.is_none() {
            let mut list = DrawList::new(rect);
            let complete = build(&mut list, res);
            let mut draws = list.into_draws();
            for d in &mut draws {
                for v in &mut d.mesh.vertices {
                    v.pos.x -= rect.x;
                    v.pos.y -= rect.y;
                }
                d.clip.x -= rect.x;
                d.clip.y -= rect.y;
            }
            let mut textures: Vec<TextureRef> = draws
                .iter()
                .filter_map(|d| match d.mesh.texture_id {
                    egui::TextureId::User(n) => Some(TextureRef(n)),
                    egui::TextureId::Managed(_) => None,
                })
                .collect();
            textures.sort_unstable();
            textures.dedup();
            let (tex, generation) = match slot.as_ref() {
                Some(b) => (b.tex, b.generation.wrapping_add(1)),
                None => (res.layer_texture(), 0),
            };
            *slot = Some(Built {
                key: key.clone(),
                anchor,
                rect,
                tex,
                generation,
                draws: draws.into(),
                complete,
                landings,
                textures,
                clock,
                shift: [0.0, 0.0],
            });
        } else if let Some(b) = slot.as_mut() {
            res.keep_textures(&b.textures);
            b.clock = clock;
            b.shift = shift.unwrap_or([0.0, 0.0]);
        }
        let [dx, dy] = shift.unwrap_or([0.0, 0.0]);
        if let Some(b) = slot.as_ref() {
            out.push_layer(GameLayer {
                at: 0,
                tex: b.tex,
                generation: b.generation,
                rect: DeviceRect {
                    x: rect.x + dx,
                    y: rect.y + dy,
                    ..rect
                },
                clip: snapped,
                alpha: u8::MAX,
                draws: Arc::clone(&b.draws),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::super::{DeviceRect, DrawList};
    use super::{LayerCache, LayerKey};

    impl LayerKey for u8 {}

    /// A run that drew while a string was pending is built
    /// again only once a string landed (or the language switched), not
    /// every frame. Fails when `complete` alone decides: built each draw.
    #[test]
    fn an_incomplete_run_waits_for_a_landing() {
        let mut res = crate::game::test_support::resources();
        let screen = DeviceRect {
            x: 0.0,
            y: 0.0,
            w: 64.0,
            h: 64.0,
        };
        let cache = LayerCache::<u8>::default();
        let builds = Cell::new(0);
        let draw = |res: &mut _| {
            let mut out = DrawList::new(screen);
            cache.draw(&mut out, res, (&1, screen, 1.0), |_, _| {
                builds.set(builds.get() + 1);
                false
            });
        };
        draw(&mut res);
        draw(&mut res);
        assert_eq!(builds.get(), 1, "no landing: kept");
        let epoch = res.strings().epoch().wrapping_add(1);
        res.strings().invalidate_all(epoch);
        draw(&mut res);
        assert_eq!(builds.get(), 2, "a landing: built again");
    }
}
