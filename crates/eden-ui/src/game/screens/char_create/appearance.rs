//! The Appearance page: four appearance picks, one expanded at a time on hover.
//!
//! | Here | Client |
//! |---|---|
//! | [`AppearancePick`] | one pick: form `CharCreate-AppearancePick` places `Label` and `Background`; on the desktop a resize moves only the selection ("label over the top 30" is the mobile layout's) |
//! | [`pick_size`] | a pick's size: `(319, ⌈n/4⌉·73 + 27)` |
//! | [`pick_rects`] | the page's layout (non-mobile): `HairStyle` top-left, `HairColor` under it, `FaceType` top-right, `SkinColor` under it; 20 from the side, 36 from the top, 40 between |
//! | [`face_side`], [`face_rect`] | side `min((H − 32 − 5(rows − 1)) / rows, (W − 47) / 4)`, at `x = 8 + (S + 5)·col`, y-up `H − (S + 5)(row + 1) − 23`; hovered ×1.15 about its centre |
//! | [`selection_rect`] | the selection frame, side `1.15(S + 6)` |
//! | [`PICK_LABELS`] | the labels by property: `0x19f`, `0x1a0`, `0x1a3`, `0x1a1`; text style 8, colour `0xffffeab8`, effect `0x10`, under the header art |
//! | [`PICK_SOUND`] | mouse-down on a face: 175330 |
//!
//! Each face is a doll: the composition root renders the current look with that property
//! varied, height −1 into creation scene `i` ([`super::create_scene`],
//! `CharCreateScreen::create_dolls`), over no background. Under each face is `fileId 164435`,
//! 2.5 units larger on each side; under the grid the `Background` (opacity 0.1); over it the
//! animated `Selection` ([`super::art::selection_ring`]). The pick's background and faces fade
//! in on expand and out on collapse ([`FADE_SECONDS`]). Divergences: the dolls use the
//! character-select card camera (head close-up) rather than the zoom step's presets 3/4/5; the
//! hover grows at once (the client springs it); the grid does not fill one face per 1/32 s.

use eden_client::ui_creation::AppearanceProperty;

use super::super::super::skin;
use super::super::super::text::{LabelText, LayoutFlags};
use super::super::super::viewport::CARD_TEXELS;
use super::super::super::widgets::label::Label;
use super::super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, UiSound, Unit,
};
use super::art;
use super::context::CreateContext;

/// The face pick sound.
pub const PICK_SOUND: UiSound = UiSound { file_id: 175_330 };

/// The picker labels, in [`AppearanceProperty::PICKERS`] order.
pub const PICK_LABELS: [u32; 4] = [0x19f, 0x1a0, 0x1a3, 0x1a1];

/// A pick's width.
pub const PICK_W: Unit = 319.0;
/// The grid pitch (`⌈n/4⌉ · 73`).
pub const PITCH: Unit = 73.0;
/// The grid's columns.
pub const COLUMNS: u8 = 4;
/// The label's height, and the collapsed stand-in pick's: forms file 96337
/// `[CharCreate-AppearancePick]` `Label = 5, 0, 300, 30, lt`.
pub const LABEL_H: Unit = 30.0;
/// The label's left in the pick (the same form row).
pub const LABEL_X: Unit = 5.0;
/// The label's width (the same form row).
pub const LABEL_W: Unit = 300.0;
/// The height beyond the rows (`+ 32 − 5`).
pub const EXTRA_H: Unit = 27.0;
/// The art under every face (`fileId 164435`), 64×64.
pub const FACE_ART: u32 = 164_435;
/// The face art's overhang on each side.
pub const FACE_ART_INFLATE: Unit = 2.5;
/// The face scale: the width the grid leaves (`32 + 15`).
pub const FACE_SPARE_W: Unit = 47.0;
/// The face scale: the height the grid leaves (`H − 32 − 5(rows − 1)`).
pub const FACE_SPARE_H: Unit = 32.0;
/// The gap between two faces.
pub const FACE_GAP: Unit = 5.0;
/// The grid's left edge (`x = 8 + (S + 5)·col`).
pub const FACE_LEFT: Unit = 8.0;
/// The grid's top above its first row's bottom edge less a pitch
/// (y-up `H − (S + 5)(row + 1) − 23`).
pub const FACE_TOP: Unit = 23.0;
/// A hovered face's scale.
pub const HOVER_SCALE: Unit = 1.15;
/// The selection frame: the selection's extra side before the scale
/// (`1.15(S + 6)`).
pub const SELECTION_PAD: Unit = 6.0;
/// The selection frame: its extra x and y-up offsets.
pub const SELECTION_SHIFT: [Unit; 2] = [3.0, 2.0];
/// The label's colour.
pub const LABEL_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// The label's text style.
pub const LABEL_STYLE: u32 = 8;
/// The label's effect.
pub const LABEL_EFFECT: u32 = 0x10;
/// `Background`'s opacity while collapsed; it fades `0.1 → 1` over 0.5 s on
/// expand and back on collapse.
pub const BACKGROUND_OPACITY: f32 = 0.1;
/// `Background`'s place in the pick (`[CharCreate-AppearancePick]`
/// `Background = 1, 16, …, lt`); its size is the pick's native size.
pub const BACKGROUND_AT: [Unit; 2] = [1.0, 16.0];
/// The page's layout (desktop): the side margin.
pub const SIDE: Unit = 20.0;
/// The page's layout: the top margin.
pub const TOP: Unit = 36.0;
/// The page's layout: the gap between two picks.
pub const GAP: Unit = 40.0;
/// At most 16 faces.
pub const MAX_FACES: u8 = 16;

/// A full fade's length, seconds: the faces, the background (`0.1 ↔ 1`) and the
/// selection (`0 ↔ 1`) alike.
pub const FADE_SECONDS: f32 = 0.5;
/// The height of every thumbnail: −1.
pub const THUMB_HEIGHT: i8 = -1;

/// `fade` (0..=1) as an alpha byte.
fn alpha(fade: f32) -> u8 {
    // 0..=255 after the clamp.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0..=255"
    )]
    let a = (255.0 * fade.clamp(0.0, 1.0)).round() as u8;
    a
}

/// The size of a pick of `count` options.
pub fn pick_size(count: u8) -> [Unit; 2] {
    let rows = count.div_ceil(COLUMNS);
    [PICK_W, f32::from(rows) * PITCH + EXTRA_H]
}

/// The face scale: a face's side in a pick of `size` with `count` options.
pub fn face_side(size: [Unit; 2], count: u8) -> Unit {
    let rows = f32::from(count.div_ceil(COLUMNS).max(1));
    let by_h = (size[1] - FACE_SPARE_H - FACE_GAP * (rows - 1.0)) / rows;
    let by_w = (size[0] - FACE_SPARE_W) / f32::from(COLUMNS);
    by_h.min(by_w).max(0.0)
}

/// Face `i`'s column and row.
fn cell(i: u8) -> (Unit, Unit) {
    (
        f32::from(i.checked_rem(COLUMNS).unwrap_or(0)),
        f32::from(i.checked_div(COLUMNS).unwrap_or(0)),
    )
}

/// Face `i`'s rect at rest in a pick at `r` with `count` options
/// (`x = 8 + (S + 5)·col`, y-up bottom `H − (S + 5)(row + 1) − 23`).
pub fn face_rect(r: Rect, count: u8, i: u8) -> Rect {
    let s = face_side([r.w, r.h], count);
    let (col, row) = cell(i);
    let pitch = s + FACE_GAP;
    Rect::new(
        r.x + FACE_LEFT + pitch * col,
        r.y + pitch * (row + 1.0) + FACE_TOP - s,
        s,
        s,
    )
}

/// `rect` grown by `d` on each side.
fn inflate(rect: Rect, d: Unit) -> Rect {
    Rect::new(rect.x - d, rect.y - d, rect.w + 2.0 * d, rect.h + 2.0 * d)
}

/// A hovered face: ×[`HOVER_SCALE`] about its centre.
pub fn hovered_rect(rest: Rect) -> Rect {
    inflate(rest, rest.w * (HOVER_SCALE - 1.0) * 0.5)
}

/// The selection's rect over face `i`.
pub fn selection_rect(r: Rect, count: u8, i: u8) -> Rect {
    let s = face_side([r.w, r.h], count);
    let (col, row) = cell(i);
    let pitch = s + FACE_GAP;
    let grow = s * (HOVER_SCALE - 1.0) * 0.5;
    let side = (s + SELECTION_PAD) * HOVER_SCALE;
    let [dx, dy] = SELECTION_SHIFT;
    Rect::new(
        r.x + FACE_LEFT + pitch * col - (grow + dx),
        r.y + pitch * (row + 1.0) + FACE_TOP + grow + dy - side,
        side,
        side,
    )
}

/// The page's four rects in a page `page_w` wide (top-down units), for picks of
/// `sizes` in [`AppearanceProperty::PICKERS`] order.
pub fn pick_rects(page_w: Unit, sizes: [[Unit; 2]; 4]) -> [Rect; 4] {
    let [hs, hc, face, skin] = sizes;
    let right = |s: [Unit; 2]| page_w - s[0] - SIDE;
    [
        Rect::new(SIDE, TOP, hs[0], hs[1]),
        Rect::new(SIDE, TOP + hs[1] + GAP, hc[0], hc[1]),
        Rect::new(right(face), TOP, face[0], face[1]),
        Rect::new(right(skin), TOP + face[1] + GAP, skin[0], skin[1]),
    ]
}

/// One appearance pick: its label, and while expanded its option tiles.
#[derive(Debug)]
pub struct AppearancePick {
    property: AppearanceProperty,
    label: Label,
    count: u8,
    selected: Option<u8>,
    expanded: bool,
    entered: bool,
    /// The background and tiles' opacity, 0..=1, toward `expanded`.
    fade: f32,
    /// The selection ring's scroll ([`super::art::ring_phase`]).
    phase: f32,
    /// A press on it collapsed reports [`Notify::Activated`] (OURS, the
    /// Armory's stacked picks expand on a press: on hover, a re-stack would
    /// expand the next pick under the pointer).
    press_expands: bool,
    /// The most options it shows: [`MAX_FACES`] (the client's limit), or the
    /// Armory's makeover ranges (OURS, up to 64 hair styles).
    max_faces: u8,
}

impl AppearancePick {
    /// A collapsed pick for `property` with label text `label`.
    pub fn new(property: AppearanceProperty, label: u32) -> Self {
        Self {
            property,
            label: Label::new(
                LabelText::client(label),
                TextSource::Authored(label),
                LABEL_STYLE,
                LABEL_EFFECT,
                LayoutFlags(0),
            )
            .with_colour(LABEL_COLOUR),
            count: 0,
            selected: None,
            expanded: false,
            entered: false,
            fade: 0.0,
            phase: 0.0,
            press_expands: false,
            max_faces: MAX_FACES,
        }
    }

    /// Reports a press while collapsed (the Armory's; see the field).
    #[must_use]
    pub fn with_press_expands(mut self) -> Self {
        self.press_expands = true;
        self
    }

    /// Shows up to `max` options (the Armory's; see the field).
    #[must_use]
    pub fn with_max_faces(mut self, max: u8) -> Self {
        self.max_faces = max;
        self
    }

    /// The current opacity of its background and tiles.
    pub fn fade(&self) -> f32 {
        self.fade
    }

    /// Ends the fade (a still picture).
    pub fn finish_fade(&mut self) {
        self.fade = if self.expanded { 1.0 } else { 0.0 };
    }

    /// Its property.
    pub fn property(&self) -> AppearanceProperty {
        self.property
    }

    /// The option count and selection.
    pub fn set_options(&mut self, count: u8, selected: Option<u8>) {
        self.count = count.min(self.max_faces);
        self.selected = selected;
    }

    /// The option count.
    pub fn count(&self) -> u8 {
        self.count
    }

    /// The selected option.
    pub fn selected(&self) -> Option<u8> {
        self.selected
    }

    /// Expanded, or collapsed to the label.
    pub fn set_expanded(&mut self, expanded: bool) {
        self.expanded = expanded;
    }

    /// Whether it shows its tiles.
    pub fn expanded(&self) -> bool {
        self.expanded
    }

    /// Whether the pointer entered since the last call (the page then
    /// expands it).
    pub fn take_entered(&mut self) -> bool {
        std::mem::take(&mut self.entered)
    }

    /// The face under `p`, in a pick at `r` (both in the same space).
    fn tile_at(&self, r: Rect, p: [Unit; 2]) -> Option<u8> {
        (0..self.count).find(|&i| {
            let t = face_rect(r, self.count, i);
            (t.x..t.x + t.w).contains(&p[0]) && (t.y..t.y + t.h).contains(&p[1])
        })
    }
}

impl Control for AppearancePick {
    fn kind(&self) -> &'static str {
        "appearance_pick"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let fade = self.fade;
        let a = alpha(fade);
        // Form `CharCreate-AppearancePick`'s `Background` at `1,16`, the
        // pick's size; always shown, fading 0.1 to 1.
        let [bx, by] = BACKGROUND_AT;
        art::face_panel(
            out,
            res,
            Rect::new(r.x + bx, r.y + by, r.w, r.h),
            view.scale,
            alpha(BACKGROUND_OPACITY + (1.0 - BACKGROUND_OPACITY) * fade),
        );
        // The form's `Label` (5, 0, 300 x 30), its text at the top.
        let label = Rect::new(r.x + LABEL_X, r.y, LABEL_W, LABEL_H);
        art::pick_header(out, res, label, view.scale, u8::MAX);
        self.label
            .draw(&FrameView::new(view.id, label, view.scale), out, res);
        if fade <= 0.0 {
            return;
        }
        let hovered = view.pointer.and_then(|p| self.tile_at(r, p));
        // The hovered face over the others, last.
        let order = (0..self.count)
            .filter(|&i| hovered != Some(i))
            .chain(hovered);
        for i in order {
            let rest = face_rect(r, self.count, i);
            let tile = if hovered == Some(i) {
                hovered_rect(rest)
            } else {
                rest
            };
            skin::image(
                out,
                res,
                FACE_ART,
                None,
                inflate(tile, FACE_ART_INFLATE),
                view.scale,
                [255, 255, 255, a],
                Blend::Alpha,
            );
            // The doll: only the expanded pick's faces are rendered (a
            // collapsing pick's scenes already show the next pick's).
            if self.expanded
                && let Some(id) = super::create_scene(usize::from(i))
            {
                let tex = res.scene_texture(id, CARD_TEXELS);
                out.push_scene_texture(
                    id,
                    tex,
                    CARD_TEXELS,
                    view.scale.to_device(tile),
                    [0.0, 0.0, 1.0, 1.0],
                    [255, 255, 255, a],
                    Blend::Alpha,
                );
            }
        }
        if let Some(i) = self.selected.filter(|&i| i < self.count) {
            art::selection_ring(
                out,
                res,
                selection_rect(r, self.count, i),
                view.scale,
                self.phase,
                a,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Enter => {
                self.entered = true;
                None
            }
            // A press on a face picks it.
            FrameEvent::Press(p) if self.expanded => {
                let local = Rect::new(0.0, 0.0, view.rect.w, view.rect.h);
                let i = self.tile_at(local, p)?;
                Some(Notify::Selected {
                    id: view.id,
                    index: u32::from(i),
                })
            }
            FrameEvent::Press(_) if self.press_expands => Some(Notify::Activated(view.id)),
            _ => None,
        }
    }

    /// The fade toward the expanded state, and the ring's scroll.
    fn advance(&mut self, _: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let target = if self.expanded { 1.0 } else { 0.0 };
        let step = if dt.is_finite() { dt.max(0.0) } else { 0.0 } / FADE_SECONDS;
        self.fade = if self.fade < target {
            (self.fade + step).min(target)
        } else {
            (self.fade - step).max(target)
        };
        if self.fade > 0.0 && self.selected.is_some() {
            self.phase = art::ring_phase(self.phase, dt);
        }
        None
    }

    fn next_tick(&self) -> Option<f32> {
        let target = if self.expanded { 1.0 } else { 0.0 };
        let fading = (self.fade - target).abs() > f32::EPSILON;
        let ring = self.fade > 0.0 && self.selected.is_some();
        (fading || ring).then_some(0.0)
    }
}

/// The page's four picks, in [`AppearanceProperty::PICKERS`] order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppearancePicks {
    /// The picks' frames.
    pub picks: [Option<FrameId>; 4],
    /// The expanded pick's index (`HairStyle` at first).
    expanded: Option<usize>,
}

impl AppearancePicks {
    /// Adds the four picks under `page`, `HairStyle` expanded.
    pub fn build(tree: &mut Tree, page: FrameId, ctx: &CreateContext) -> Self {
        let mut picks = [None; 4];
        for ((slot, property), label) in picks
            .iter_mut()
            .zip(AppearanceProperty::PICKERS)
            .zip(PICK_LABELS)
        {
            let mut pick = AppearancePick::new(property, label);
            pick.set_expanded(property == AppearanceProperty::HairStyle);
            let id = tree.add(
                page,
                FrameSpec::new(Rect::new(0.0, 0.0, PICK_W, LABEL_H), Box::new(pick)),
            );
            tree.set_identity(
                id,
                Some(u32::try_from(slot_index(property)).unwrap_or(0)),
                None,
            );
            *slot = Some(id);
        }
        let out = Self {
            picks,
            expanded: Some(slot_index(AppearanceProperty::HairStyle)),
        };
        out.refresh(tree, ctx);
        out
    }

    /// The expanded pick's property: the one whose dolls render.
    pub fn expanded(&self) -> Option<AppearanceProperty> {
        self.expanded
            .and_then(|i| AppearanceProperty::PICKERS.get(i).copied())
    }

    /// Every pick's fade at its end (a still picture).
    pub fn finish_fades(&self, tree: &mut Tree) {
        for id in self.picks.into_iter().flatten() {
            if let Some(pick) = tree.control_mut::<AppearancePick>(id) {
                pick.finish_fade();
            }
        }
    }

    /// Which pick `id` is.
    pub fn index_of(&self, id: FrameId) -> Option<usize> {
        self.picks.iter().position(|&p| p == Some(id))
    }

    /// Counts and selection of every pick from `ctx`.
    pub fn refresh(&self, tree: &mut Tree, ctx: &CreateContext) {
        for (id, property) in self.picks.iter().zip(AppearanceProperty::PICKERS) {
            if let Some(id) = *id
                && let Some(pick) = tree.control_mut::<AppearancePick>(id)
            {
                pick.set_options(ctx.option_count(property), ctx.appearance_value(property));
            }
        }
    }

    /// Lays out the picks in `page` (its current rect).
    pub fn layout(&self, tree: &mut Tree, page: FrameId) {
        let page_w = tree.content_size(page)[0];
        let mut sizes = [[PICK_W, LABEL_H]; 4];
        for (size, id) in sizes.iter_mut().zip(self.picks) {
            if let Some(id) = id
                && let Some(pick) = tree.control_mut::<AppearancePick>(id)
            {
                *size = pick_size(pick.count());
            }
        }
        for (rect, id) in pick_rects(page_w, sizes).into_iter().zip(self.picks) {
            if let Some(id) = id
                && tree.rect(id) != Some(rect)
            {
                tree.set_rect(id, rect);
            }
        }
    }

    /// A pick the pointer entered expands, the others collapse. Returns whether one
    /// did.
    pub fn follow_hover(&mut self, tree: &mut Tree) -> bool {
        // Every pick's flag is taken, so one entered in the same batch does
        // not expand at a later poll while the pointer is elsewhere.
        let mut entered = None;
        for (i, &id) in self.picks.iter().enumerate() {
            let took = id
                .and_then(|id| tree.control_mut::<AppearancePick>(id))
                .is_some_and(AppearancePick::take_entered);
            if took && entered.is_none() {
                entered = Some(i);
            }
        }
        let Some(entered) = entered else {
            return false;
        };
        self.expanded = Some(entered);
        for (i, id) in self.picks.iter().enumerate() {
            if let Some(id) = *id
                && let Some(pick) = tree.control_mut::<AppearancePick>(id)
            {
                pick.set_expanded(i == entered);
            }
        }
        true
    }
}

/// `property`'s child code (its `PICKERS` index).
fn slot_index(property: AppearanceProperty) -> usize {
    AppearanceProperty::PICKERS
        .iter()
        .position(|&p| p == property)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::float_cmp)] // exact design units
    fn sizes_and_layout_follow_the_client() {
        assert_eq!(pick_size(10), [319.0, 3.0 * 73.0 + 27.0]);
        assert_eq!(pick_size(16), [319.0, 4.0 * 73.0 + 27.0]);
        let r = pick_rects(
            1024.0,
            [pick_size(9), pick_size(8), pick_size(7), pick_size(6)],
        );
        assert_eq!((r[0].x, r[0].y), (20.0, 36.0));
        assert_eq!(r[1].y, 36.0 + pick_size(9)[1] + 40.0);
        assert_eq!(r[2].x, 1024.0 - 319.0 - 20.0);
        assert_eq!(r[3].y, 36.0 + pick_size(7)[1] + 40.0);
        // At the queried size the faces are 68 on a 73 pitch, from (8, 28).
        let pick = Rect::new(0.0, 0.0, 319.0, pick_size(9)[1]);
        assert_eq!(face_side([pick.w, pick.h], 9), 68.0);
        assert_eq!(face_rect(pick, 9, 0), Rect::new(8.0, 28.0, 68.0, 68.0));
        assert_eq!(face_rect(pick, 9, 5), Rect::new(81.0, 101.0, 68.0, 68.0));
        let sel = selection_rect(pick, 9, 0);
        assert!((sel.w - 74.0 * 1.15).abs() < 1e-3);
        let face = hovered_rect(face_rect(pick, 9, 0));
        assert!((sel.x - (face.x - 3.0)).abs() < 1e-3, "{sel:?} vs {face:?}");
    }

    /// Two picks entered in one batch: the first expands, and the other's
    /// flag goes too, so the next poll expands nothing. Fails if only the
    /// first flag is taken: the second expands at the next poll.
    #[test]
    fn a_second_pick_entered_in_one_batch_does_not_expand_later() {
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let root = tree.root();
        let mut picks = AppearancePicks::default();
        for (slot, property) in picks.picks.iter_mut().zip(AppearanceProperty::PICKERS) {
            let mut pick = AppearancePick::new(property, 0);
            pick.entered = true;
            *slot = Some(tree.add(
                root,
                FrameSpec::new(Rect::new(0.0, 0.0, PICK_W, LABEL_H), Box::new(pick)),
            ));
        }
        assert!(picks.follow_hover(&mut tree));
        assert_eq!(picks.expanded, Some(0));
        assert!(!picks.follow_hover(&mut tree), "no flag left");
        assert_eq!(picks.expanded, Some(0));
    }

    #[test]
    fn a_press_on_a_tile_selects_it_only_while_expanded() {
        use crate::game::{ScaleInputs, UiScale, UiScaleLevel};
        let heights = crate::game::test_support::stepped_heights();
        let scale = UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &heights,
            [1024, 768],
        );
        let view = FrameView::new(FrameId(1), Rect::new(0.0, 0.0, 319.0, 300.0), &scale);
        let mut pick = AppearancePick::new(AppearanceProperty::Face, 0x1a3);
        pick.set_options(6, Some(0));
        let local = Rect::new(0.0, 0.0, 319.0, 300.0);
        let t5 = face_rect(local, 6, 5);
        let at = [t5.x + 1.0, t5.y + 1.0];
        assert_eq!(pick.event(&view, FrameEvent::Press(at)), None, "collapsed");
        pick.set_expanded(true);
        assert_eq!(
            pick.event(&view, FrameEvent::Press(at)),
            Some(Notify::Selected {
                id: FrameId(1),
                index: 5
            })
        );
        let t7 = face_rect(local, 6, 7);
        assert_eq!(
            pick.event(&view, FrameEvent::Press([t7.x + 1.0, t7.y + 1.0])),
            None,
            "past the count"
        );
    }
}
