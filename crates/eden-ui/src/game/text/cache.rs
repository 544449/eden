//! Layouts kept by what they read ([`LayoutCache`]).

use super::{AnchorStyle, Laid, Rect, RunContent, TextRequest, TextRun, UiScale, Unit};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// The most layouts [`LayoutCache`] holds; past it a new layout is not kept
/// until a frame end drops the unused ones.
pub const LAYOUT_CACHE_CAP: usize = 1024;

/// What a layout reads, owned: the runs, the anchors, the slots' text, the
/// size of the request's rect ([`layout_size`]), its look and flags, the
/// scale, and the faces' version. Where the rect is, the frame and its
/// generation are not read by a layout, so a moved window lays nothing out
/// again, and equal cells, a measure and the draw share one entry.
#[derive(Clone, PartialEq)]
pub(super) struct LayoutKey {
    pub(super) runs: Vec<TextRun>,
    pub(super) anchors: Vec<AnchorStyle>,
    pub(super) slots: Vec<String>,
    pub(super) size: [u32; 2],
    pub(super) style: u32,
    pub(super) extra_effects: u32,
    pub(super) colour: Option<[u8; 4]>,
    pub(super) flags: u32,
    pub(super) hovered_anchor: Option<u16>,
    pub(super) scale: UiScale,
    pub(super) faces: u64,
}

impl LayoutKey {
    pub(super) fn of(runs: &[TextRun], req: &TextRequest<'_>, scale: &UiScale, faces: u64) -> Self {
        Self {
            runs: runs.to_vec(),
            anchors: req.text.anchors.clone(),
            slots: req.slots.iter().map(|s| s.literal().to_owned()).collect(),
            size: size_bits(req.rect),
            style: req.style,
            extra_effects: req.extra_effects,
            colour: req.colour,
            flags: req.flags.0,
            hovered_anchor: req.hovered_anchor,
            scale: *scale,
            faces,
        }
    }

    /// Whether this key is the one `runs` and `req` would make, without
    /// building it.
    pub(super) fn matches(
        &self,
        runs: &[TextRun],
        req: &TextRequest<'_>,
        scale: &UiScale,
        faces: u64,
    ) -> bool {
        self.runs == runs
            && self.anchors == req.text.anchors
            && self.slots.len() == req.slots.len()
            && self
                .slots
                .iter()
                .zip(req.slots)
                .all(|(a, b)| a == b.literal())
            && self.size == size_bits(req.rect)
            && self.style == req.style
            && self.extra_effects == req.extra_effects
            && self.colour == req.colour
            && self.flags == req.flags.0
            && self.hovered_anchor == req.hovered_anchor
            && self.scale == *scale
            && self.faces == faces
    }
}

/// The width and height a text is laid out in: `rect`'s to a 256th of a
/// unit. A control that takes a width as right less left gets another last
/// bit at each place of its window, which must not be another layout.
pub(super) fn layout_size(rect: Rect) -> [Unit; 2] {
    /// From here on an `f32` has no finer step.
    const WHOLE: Unit = 32_768.0;
    [rect.w, rect.h].map(|v| {
        if v.abs() < WHOLE {
            (v * 256.0).round() / 256.0
        } else {
            v
        }
    })
}

pub(super) fn size_bits(rect: Rect) -> [u32; 2] {
    layout_size(rect).map(f32::to_bits)
}

/// A hash of the characters, the slots, the rect's size, the flags and the
/// look: the [`LayoutCache`] bucket; [`LayoutKey::matches`] decides a hit. A
/// bucket holds one layout, so one text drawn in two colours needs two: they
/// would drop each other's layout in every frame.
pub(super) fn layout_hash(runs: &[TextRun], req: &TextRequest<'_>, scale: &UiScale) -> u64 {
    let mut h = DefaultHasher::new();
    for run in runs {
        match &run.content {
            RunContent::Text(chars) => chars.hash(&mut h),
            RunContent::Slot(n) => n.hash(&mut h),
        }
        let look = run.style;
        (look.colour, look.flags, look.font_slot, look.anchor).hash(&mut h);
    }
    for slot in req.slots {
        slot.literal().hash(&mut h);
    }
    size_bits(req.rect).hash(&mut h);
    (req.flags.0, req.style, scale.font_unit.to_bits()).hash(&mut h);
    (req.colour, req.extra_effects, req.hovered_anchor).hash(&mut h);
    h.finish()
}

/// Layouts by what they read ([`LayoutKey`]), so text drawn or measured
/// the same way each frame is laid out once. Entries no frame used are
/// dropped at the frame end; at most [`LAYOUT_CACHE_CAP`]. Lives in
/// `Resources`.
#[derive(Default)]
pub struct LayoutCache {
    pub(super) laid: HashMap<u64, (LayoutKey, Arc<Laid>, u64)>,
    pub(super) epoch: u64,
}

impl std::fmt::Debug for LayoutCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LayoutCache")
            .field("len", &self.laid.len())
            .field("epoch", &self.epoch)
            .finish_non_exhaustive()
    }
}

impl LayoutCache {
    /// The layout cached for this request, marked used this frame.
    pub(super) fn get(
        &mut self,
        hash: u64,
        runs: &[TextRun],
        req: &TextRequest<'_>,
        scale: &UiScale,
        faces: u64,
    ) -> Option<Arc<Laid>> {
        let epoch = self.epoch;
        let (key, laid, used) = self.laid.get_mut(&hash)?;
        if !key.matches(runs, req, scale, faces) {
            return None;
        }
        *used = epoch;
        Some(Arc::clone(laid))
    }

    /// Keeps `laid` under `key`, replacing a different key in its bucket;
    /// nothing new past the cap.
    pub(super) fn insert(&mut self, hash: u64, key: LayoutKey, laid: Arc<Laid>) {
        if self.laid.len() >= LAYOUT_CACHE_CAP && !self.laid.contains_key(&hash) {
            return;
        }
        self.laid.insert(hash, (key, laid, self.epoch));
    }

    /// How many layouts are cached.
    pub fn len(&self) -> usize {
        self.laid.len()
    }

    /// Whether none is.
    pub fn is_empty(&self) -> bool {
        self.laid.is_empty()
    }

    /// Ends a frame: drops every layout the frame did not use.
    pub fn end_frame(&mut self) {
        let epoch = self.epoch;
        self.laid.retain(|_, (_, _, used)| *used == epoch);
        self.epoch = epoch.wrapping_add(1);
    }
}
