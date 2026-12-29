//! The card select: the 3D card carousel the character-select ring and every character-creation
//! card page are built on (extracted from `card_ring.rs`, whose `CardRing` is the character
//! selector on top of this).
//!
//! One carousel, parameterised by [`CardSelectParams`] (card size, spline depth, pixel
//! divisor, `visibleCards`). Every rule below is the client's:
//!
//! - Face = the inner `0.875` of the card.
//! - `visibleCards − 1` spline points on a half circle, radius `(R + cardW) / 2`,
//!   `z = depth0 + s·(depth1 − depth0)·sin a`; `R = 2`, fov `1.308997` unless
//!   `cardH · 1.2 ≥ 2 / aspect`.
//! - Uniform Catmull-Rom with clamped end points.
//! - Camera at `z = −1.3032` looking at the origin, `+y` up.
//! - Card `i` at `t = view + i / (v − 1) + 0.5 − ((n − 1) / 2) / (v − 1)`, drawn iff
//!   `0 ≤ t ≤ 1`.
//! - View clamped to `±((n − 1) / 2 − (v / 2 − 2)) / (v − 1)`, else held at 0.
//! - Card scale springs to 1.2 when grown, else 1.1 when hovered, else 1.0 (0.1 s).
//! - View springs to its target, 0.5 s; hover scroll in the outer eighths; wheel.
//! - A press on an enabled card selects it and scrolls it into `[0.1, 0.9]` (only a touch
//!   press skips the scroll); a drag selects nothing; double click activates; the arrow keys
//!   wrap.
//! - Hover per card: every drawn card under the pointer, or the selection; a press takes the
//!   first hit in card order.
//! - Card frame geoset, corner bones, lit layer + specular layer; selection glow.
//! - Intro flip-in, staggered; sounds 175330 / 175326 / 175324.
//! - Card text: the frame's default style, white (enabled) or `0xa0` grey; built in a
//!   card-pixel rect; horizontal centred with its bottom `0.46875 · H` below the card centre;
//!   vertical text has its bottom `0.46875 · W` right of the centre.
//! - Card pixel size: the card rect at `z = depth1`, projected, `× frame / 2 / divisor`.
//!
//! Eden divergences (`card_ring.rs` has the ring's own):
//! - **Projected 2D meshes, no depth test**: each card's models are posed and
//!   projected on the CPU and painted far first by eye distance, the frame
//!   split around the face and the glow (`model::frame_meshes`).
//! - **Hit test by rect**, not a cone test of the models on the mouse ray.
//! - **No touch or gamepad cursor**: the touch drag's smoothed scroll and the
//!   gamepad cursor's select-under-pointer are not modelled.
//! - **Keys need the keyboard focus**; the vertical wheel stands in for the
//!   horizontal one.
//! - **Card text** is laid out flat by `text.rs` and each band quad's corners
//!   are carried onto the card through its pose (the client poses its text
//!   models with the card).
//! - The card material's other flags and the texture ops other than 0 (opaque) and 1 (cut-out) are
//!   not modelled.
//!
//! The frame geoset is read from the game executable at run time (`eden_client::ui_card_mesh`);
//! [`parametric_frame`] is Eden-authored, fitted to that geoset's extents; the specular texture is
//! generated from its formula.

pub(crate) mod model;

use std::cell::RefCell;
use std::sync::Arc;

use eden_client::ui_card_mesh::CardFrameMesh;
use egui::epaint::Pos2;

use super::scale::{Rect, Unit};
use super::skin;
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::tree::{
    control::FrameView, input::ButtonEvent, input::FrameEvent, input::KeyEvent, input::KeyOutcome,
    input::MouseButton, input::Notify, input::UiKey,
};
use super::{Blend, DeviceRect, DrawList, Resources, TextureRef, UiSound};

pub use model::{
    CardPlace, CardPose, CardSelectParams, FrameLight, RingEvent, SelectCamera, card_pixels,
    card_t, parametric_frame, project_card, specular_texture, spline, spline_points, view_limit,
};
use model::{
    card_point, ease, face_mesh, frame_geometry, frame_meshes, selection_glow, specular_meshes,
    squash, unit_byte,
};

/// At least two cards are visible.
pub const MIN_VISIBLE_CARDS: usize = 2;
/// The face's share of the card on each axis.
pub const CARD_INNER: f32 = 0.875;
/// The camera's eye, `z`.
pub const EYE_Z: f32 = -1.303_225_3;
/// Scale target of a grown card, the player's last select.
pub const SCALE_SELECTED: f32 = 1.2;
/// Scale target of a hovered or selected card.
pub const SCALE_HOVERED: f32 = 1.1;
/// A card's scale spring, seconds.
pub const SCALE_SMOOTH: f32 = 0.1;
/// The view's spring, seconds.
pub const VIEW_SMOOTH: f32 = 0.5;
/// Pointer x (normalised, −1 … 1) beyond which the view scrolls.
pub const HOVER_EDGE: f32 = 0.75;
/// Scroll rate at the frame's edge, spline units per second × `visibleCards`.
pub const HOVER_RATE: f32 = 8.0;
/// Horizontal wheel: spline units per delta unit × `visibleCards`.
pub const WHEEL_RATE: f32 = -0.013_333_334;
/// `Select` keeps the selected card inside this span of the spline.
pub const KEEP_IN: [f32; 2] = [0.1, 0.9];
/// The frame mesh's texture: a uniform grey. The frame's look is its lit bevel ([`FrameLight`]).
pub const ART_FRAME: u32 = 164_307;
/// 164307's texel, used while the art is unavailable.
pub const FRAME_TEXEL: [u8; 3] = [120, 124, 120];
/// The frame's second layer is [`specular_texture`], this many texels square.
pub const SPECULAR_SIZE: u16 = 32;
/// Each corner bone sits this far inside the face rect's corner, on both axes.
pub const BONE_INSET: f32 = 0.180_36;
/// The face quad's depth, card space.
pub const FACE_Z: f32 = -0.005;
/// The selection model's depth, card space.
pub const GLOW_Z: f32 = -0.015;
/// The selected card's glow: a scrolling gold strip (256 × 64: sparkles over `v 0–0.5`, flames over
/// `0.5–1`).
pub const ART_SELECTION: u32 = 164_397;
/// The glow band's width inside the FACE edge, world units.
pub const SELECTION_BAND: f32 = 0.023_437_5;
/// The glow's scroll, texture `u` per second (phase `+= dt·0.5` mod 1).
pub const SELECTION_SCROLL: f32 = 0.5;
/// The longest the intro waits for the cards' faces, seconds
/// ([`CardSelect::hold_intro`]).
pub const INTRO_HOLD_MAX: f32 = 1.0;
/// A card's flip-in spring, seconds (the ease a new card gets: 0 → 1).
pub const FLIP_SMOOTH: f32 = 0.2;
/// Card `i` starts flipping in `FLIP_STAGGER · i / (n − 1)` seconds into the intro.
pub const FLIP_STAGGER: f32 = 0.5;
/// The select sound. The parent's select is silent.
pub const SOUND_SELECT: u32 = 175_330;
/// A drawn card was hovered or left (or selected); silent in the first frame.
pub const SOUND_HOVER: u32 = 175_324;
/// A card's flip-in starts (once per card).
pub const SOUND_INTRO: u32 = 175_326;
/// A face drawn with no art: this flat grey. Eden's no-archive fallback
/// only (the silhouette `fileId 164398` failed to load); the client always has
/// a face material.
pub const PLACEHOLDER_COLOUR: [u8; 4] = [96, 96, 96, 255];
/// Card text: the text's bottom sits this share of the card's pixel height below the centre.
pub const TEXT_INSET: f32 = 0.468_75;
/// Card text colour of an enabled card: white.
pub const TEXT_ENABLED: [u8; 4] = [255, 255, 255, 255];
/// Card text colour of a disabled card: `0xffa0a0a0`.
pub const TEXT_DISABLED: [u8; 4] = [0xa0, 0xa0, 0xa0, 255];

/// "Settled": the view is this close to its target (`|view − target| < 0.001`; wheel).
const SETTLED: f32 = 0.001;

/// One card's animation state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CardAnim {
    /// `[scale, velocity]` (smooth [`SCALE_SMOOTH`]).
    pub(crate) scale: [f32; 2],
    /// `[flip, velocity]`: 0 lying flat, 1 upright.
    pub(crate) flip: [f32; 2],
    /// The flip-in has started.
    pub(crate) flipping: bool,
    /// The selection glow's scroll phase.
    pub(crate) phase: f32,
    /// Hovered, or the selection.
    pub(crate) lit: bool,
    /// Grown: the player's last select (it is cleared on every other card; the parent's select
    /// never touches it).
    pub(crate) grown: bool,
}

impl CardAnim {
    pub(crate) const NEW: Self = Self {
        scale: [1.0, 0.0],
        flip: [0.0, 0.0],
        flipping: false,
        phase: 0.0,
        lit: false,
        grown: false,
    };
}

/// A card's text: a client string, drawn on the card ([`CardSelect::paint`]).
#[derive(Clone, Debug)]
pub struct CardLabel {
    /// The text.
    pub text: LabelText,
    /// Laid along the card, reading upward (the profession page's cards).
    pub vertical: bool,
}

/// What a card's face shows this frame ([`CardSelect::paint`]'s callback).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FaceArt {
    /// A scene rendered into `tex` (mechanism B): `(scene, target)`.
    Scene(super::ViewportId, TextureRef, [u32; 2]),
    /// A texture with `uv` `[u0, v0, u1, v1]`, drawn with `blend` (op 0 or 1).
    Image(TextureRef, [f32; 4], Blend),
    /// No art: [`PLACEHOLDER_COLOUR`].
    Solid,
}

/// The card select itself: its cards, selection, view, intro and input. The
/// face each card draws is its owner's ([`Self::paint`]).
#[derive(Debug)]
pub struct CardSelect {
    pub(crate) params: CardSelectParams,
    pub(crate) selected: Option<usize>,
    /// `[view, velocity]`, spline units.
    pub(crate) view: [f32; 2],
    /// The view's target.
    pub(crate) target: f32,
    /// Per card.
    pub(crate) anims: Vec<CardAnim>,
    /// Per card: its text, if any.
    labels: Vec<Option<CardLabel>>,
    /// Per card: enabled (white text; the owner greys the art).
    enabled: Vec<bool>,
    /// 0 and 1 are the first two frames; the intro clock runs from 2.
    pub(crate) intro_stage: u8,
    /// Seconds since the intro clock started.
    intro_time: f32,
    /// [`Self::hold_intro`]: held now, and for how long so far.
    intro_held: (bool, f32),
    pub(crate) hovered: Option<usize>,
    events: Vec<RingEvent>,
    /// The frame geoset: the exe's, else [`parametric_frame`].
    frame_mesh: CardFrameMesh,
    /// [`specular_texture`], registered at the first draw of a card.
    pub(crate) specular: RefCell<Option<TextureRef>>,
    /// The display order: `order[position]` is a card index.
    order: Vec<usize>,
    /// Its inverse: `position[card index]`.
    position: Vec<usize>,
    /// The backdrop chapter's light ([`FrameLight`]).
    light: FrameLight,
    /// Cards from this index on are hollow ([`Self::set_hollow_from`]).
    hollow_from: usize,
    /// Queued for `Control::take_sounds`.
    sounds: Vec<UiSound>,
}

impl CardSelect {
    /// A carousel of `count` cards with nothing selected, the view at 0.
    pub fn new(params: CardSelectParams, count: usize) -> Self {
        let mut params = params;
        params.visible = params.visible.max(MIN_VISIBLE_CARDS);
        Self {
            params,
            selected: None,
            view: [0.0; 2],
            target: 0.0,
            anims: vec![CardAnim::NEW; count],
            labels: vec![None; count],
            enabled: vec![true; count],
            intro_stage: 0,
            intro_time: 0.0,
            intro_held: (false, 0.0),
            hovered: None,
            events: Vec::new(),
            frame_mesh: parametric_frame(),
            specular: RefCell::new(None),
            order: (0..count).collect(),
            position: (0..count).collect(),
            light: FrameLight::CH4,
            hollow_from: count,
            sounds: Vec::new(),
        }
    }

    /// The parameters.
    pub fn params(&self) -> &CardSelectParams {
        &self.params
    }

    /// Sets `visibleCards`, raised to [`MIN_VISIBLE_CARDS`].
    pub fn set_visible_cards(&mut self, visible: usize) {
        self.params.visible = visible.max(MIN_VISIBLE_CARDS);
        self.clamp_view();
    }

    /// The card frame geoset read from the exe (`CardFrameMesh::open`). An
    /// empty mesh selects [`parametric_frame`], a deviation.
    pub fn set_frame_mesh(&mut self, mesh: CardFrameMesh) {
        self.frame_mesh = if mesh.is_empty() {
            parametric_frame()
        } else {
            mesh
        };
    }

    /// The frame geoset in use.
    pub fn frame_mesh(&self) -> &CardFrameMesh {
        &self.frame_mesh
    }

    /// The backdrop's light on the frames ([`FrameLight::for_chapter_pref`]);
    /// Ch4's until set.
    pub fn set_light(&mut self, light: FrameLight) {
        self.light = light;
    }

    /// The light on the frames.
    pub fn light(&self) -> &FrameLight {
        &self.light
    }

    /// Card `i`'s text, and whether it is enabled.
    pub fn set_label(&mut self, i: usize, label: Option<CardLabel>) {
        if let Some(slot) = self.labels.get_mut(i) {
            *slot = label;
        }
    }

    /// Card `i`'s text, if any.
    pub fn label(&self, i: usize) -> Option<&CardLabel> {
        self.labels.get(i).and_then(Option::as_ref)
    }

    /// An enabled card draws white text, a disabled one `0xa0` grey.
    pub fn set_enabled(&mut self, i: usize, enabled: bool) {
        if let Some(slot) = self.enabled.get_mut(i) {
            *slot = enabled;
        }
    }

    /// Whether card `i` is enabled.
    pub fn is_enabled(&self, i: usize) -> bool {
        self.enabled.get(i).copied().unwrap_or(false)
    }

    /// Cards `n.` are hollow: selecting one grows it but leaves no selection (the character-select
    /// ring's empty slots). Default: none are.
    pub fn set_hollow_from(&mut self, n: usize) {
        self.hollow_from = n;
    }

    /// Whether card `i` is hollow ([`Self::set_hollow_from`]).
    pub fn is_hollow(&self, i: usize) -> bool {
        i >= self.hollow_from && i < self.len()
    }

    /// Ends the intro: every card upright now, the view at its target, the
    /// selection lit, and no sound queued for any of it.
    pub fn finish_intro(&mut self) {
        self.intro_stage = 2;
        self.view = [self.target, 0.0];
        let selected = self.selected;
        for (i, a) in self.anims.iter_mut().enumerate() {
            a.flip = [1.0, 0.0];
            a.flipping = true;
            a.lit = selected == Some(i);
        }
    }

    /// Keeps the cards edge-on while `held` (their faces still load), for [`INTRO_HOLD_MAX`] at
    /// most over the ring's life. The client loads the faces in its first frames, before the clock
    /// runs.
    pub fn hold_intro(&mut self, held: bool) {
        self.intro_held.0 = held;
    }

    /// Run on each show of a creation card page: the intro clock and stage back to 0, every card's
    /// flip back to 0 with target 1 (its velocity kept) and not started, so the cards flip in
    /// again, staggered.
    pub fn restart_intro(&mut self) {
        self.intro_stage = 0;
        self.intro_time = 0.0;
        for a in &mut self.anims {
            a.flip[0] = 0.0;
            a.flipping = false;
        }
    }

    /// Clear and re-add, to `count` cards: fresh cards in the card order (none grown, no text), the
    /// selection kept and clamped (`None` with no cards), the view kept.
    pub fn rebuild(&mut self, count: usize) {
        self.anims = vec![CardAnim::NEW; count];
        self.labels.resize(count, None);
        self.enabled.resize(count, true);
        self.order = (0..count).collect();
        self.position = (0..count).collect();
        self.hovered = self.hovered.filter(|&h| h < count);
        self.selected = self
            .selected
            .filter(|_| count > 0)
            .map(|s| s.min(count.saturating_sub(1)));
        self.clamp_view();
    }

    /// The number of cards.
    pub fn card_count(&self) -> usize {
        self.len()
    }

    /// Sets the display order: `order[position]` is a card index. Anything
    /// but a permutation of `0..n` restores the card order. The view is kept,
    /// the selection glides into `[0.1, 0.9]`, and every card flips in again.
    /// Programmatic: no notify, no sound.
    pub fn set_order(&mut self, order: Vec<usize>) {
        let n = self.len();
        let mut position = vec![usize::MAX; n];
        let mut whole = order.len() == n;
        for (at, &i) in order.iter().enumerate() {
            match position.get_mut(i) {
                Some(slot) if *slot == usize::MAX => *slot = at,
                _ => whole = false,
            }
        }
        (self.order, self.position) = if whole {
            (order, position)
        } else {
            ((0..n).collect(), (0..n).collect())
        };
        self.anims = vec![CardAnim::NEW; n];
        if let Some(s) = self.selected {
            self.select(s, true);
        }
        self.clamp_view();
    }

    /// [`Self::set_order`], each card keeping its flip and size: the cards
    /// change places without flipping in again.
    pub fn reorder(&mut self, order: Vec<usize>) {
        let anims = std::mem::take(&mut self.anims);
        self.anims.clone_from(&anims);
        self.set_order(order);
        self.anims = anims;
    }

    /// The display order ([`Self::set_order`]).
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// Card `i`'s place in the display order.
    fn pos(&self, i: usize) -> usize {
        self.position.get(i).copied().unwrap_or(i)
    }

    /// The selected card.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// The card the player selected last (the grown one).
    pub fn grown(&self) -> Option<usize> {
        self.anims.iter().position(|a| a.grown)
    }

    /// Clears the selection: no scroll; the grown card stays grown.
    pub fn clear_selection(&mut self) {
        self.selected = None;
    }

    /// `visibleCards`.
    pub fn visible_cards(&self) -> usize {
        self.params.visible
    }

    /// The view, spline units.
    pub fn view_pos(&self) -> f32 {
        self.view[0]
    }

    /// The parent's select: selects `index` (ignored out of range) and scrolls it into
    /// `[0.1, 0.9]`, gliding when `animate`. No notify, no sound, the card does not grow. A hollow
    /// card clears the selection instead.
    pub fn select(&mut self, index: usize, animate: bool) {
        if index >= self.len() {
            return;
        }
        if self.is_hollow(index) {
            self.clear_selection();
            return;
        }
        self.selected = Some(index);
        self.keep_in_view(index);
        if !animate {
            self.view = [self.target, 0.0];
        }
        self.clamp_view();
    }

    /// An arrow key: `delta` cards on in the display order, wrapping; queues the selection. Returns
    /// its card index.
    pub fn step(&mut self, delta: i32) -> Option<usize> {
        let n = i64::try_from(self.len()).ok().filter(|&n| n > 0)?;
        let from = match self.selected {
            Some(s) => i64::try_from(self.pos(s)).ok()?,
            None if delta < 0 => 0,
            None => n.saturating_sub(1),
        };
        let to = from.saturating_add(i64::from(delta)).rem_euclid(n);
        let to = *self.order.get(usize::try_from(to).ok()?)?;
        self.user_select(to, true);
        Some(to)
    }

    /// The events since the last call, oldest first.
    pub fn take_events(&mut self) -> Vec<RingEvent> {
        std::mem::take(&mut self.events)
    }

    /// The drawn cards for a carousel frame at `frame` (absolute frame
    /// units), in paint order: far first.
    pub fn places(&self, frame: Rect) -> Vec<CardPlace> {
        let n = self.len();
        let visible = self.params.visible;
        let camera = SelectCamera::new([frame.w, frame.h], &self.params);
        let points = spline_points(visible, &camera);
        let mut out: Vec<CardPlace> = (0..n)
            .filter_map(|i| {
                let t = card_t(self.pos(i), n, visible, self.view[0]);
                if !(0.0..=1.0).contains(&t) {
                    return None;
                }
                let (pos, tan) = spline(&points, t);
                let anim = self.anims.get(i).copied().unwrap_or(CardAnim::NEW);
                let (rect, face, depth) = project_card(frame, &camera, pos, tan, anim.scale[0]);
                let pose = CardPose::new(pos, tan, anim.scale[0], anim.flip[0]);
                // The flip-in turns the card about its horizontal axis by
                // `(flip − 1)·π/2`: flat, its height shrinks by `sin(flip·π/2)`.
                let tilt = (anim.flip[0].clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2).sin();
                let (rect, face) = (squash(rect, tilt), squash(face, tilt));
                Some(CardPlace {
                    index: i,
                    t,
                    rect,
                    face,
                    depth,
                    selected: self.selected == Some(i),
                    pose,
                })
            })
            .collect();
        out.sort_by(|a, b| {
            b.depth
                .total_cmp(&a.depth)
                .then(self.pos(a.index).cmp(&self.pos(b.index)))
        });
        out
    }

    /// The card a press at `p` (absolute frame units) lands on: the first drawn card in card order
    /// that it hits.
    pub fn hit(&self, frame: Rect, p: [Unit; 2]) -> Option<usize> {
        self.hits(frame, p).into_iter().min()
    }

    /// Every drawn card under `p`: each card is tested on its own, so overlapping cards are all
    /// hovered.
    fn hits(&self, frame: Rect, p: [Unit; 2]) -> Vec<usize> {
        self.places(frame)
            .iter()
            .filter(|c| c.rect.hit(p))
            .map(|c| c.index)
            .collect()
    }

    fn len(&self) -> usize {
        self.anims.len()
    }

    pub(crate) fn settled(&self) -> bool {
        (self.view[0] - self.target).abs() < SETTLED
    }

    /// Grown → 1.2, else hovered → 1.1, else 1.0. The hover used is the last frame's.
    fn scale_goal(&self, i: usize) -> f32 {
        match self.anims.get(i) {
            Some(a) if a.grown => SCALE_SELECTED,
            Some(a) if a.lit => SCALE_HOVERED,
            _ => 1.0,
        }
    }

    /// The start of a frame: the stage counter, then, from the third frame, the intro clock; card
    /// `i` starts flipping in once the clock passes `FLIP_STAGGER · i / (n − 1)`.
    ///
    /// Assumed: with ONE card the client's delay is `0 / 0` (NaN) and the card
    /// would never flip in; Eden starts it at once.
    fn intro(&mut self, dt: f32) {
        match self.intro_stage {
            0 => self.intro_stage = 1,
            1 => self.intro_stage = 2,
            _ => self.intro_time += dt,
        }
        let last = idx_f32(self.anims.len().saturating_sub(1));
        let clock = self.intro_time;
        let stage2 = self.intro_stage == 2;
        let position = &self.position;
        for (i, a) in self.anims.iter_mut().enumerate() {
            // The client's cards are in display order.
            let at = position.get(i).copied().unwrap_or(i);
            let delay = if last > 0.0 {
                FLIP_STAGGER * idx_f32(at) / last
            } else {
                0.0
            };
            if !a.flipping && stage2 && clock - delay > 0.0 {
                a.flipping = true;
                self.sounds.push(UiSound {
                    file_id: SOUND_INTRO,
                });
            }
            if a.flipping {
                ease(&mut a.flip, 1.0, FLIP_SMOOTH, dt);
            }
        }
    }

    /// The player's select of `index`: its sound, the selection and the event, the card grown, and
    /// the gliding scroll into `[0.1, 0.9]` (skipped only during a touch press). A hollow card
    /// leaves no selection.
    fn user_select(&mut self, index: usize, scroll: bool) {
        if index >= self.len() {
            return;
        }
        self.sounds.push(UiSound {
            file_id: SOUND_SELECT,
        });
        self.events.push(RingEvent::Selected(index));
        self.selected = (!self.is_hollow(index)).then_some(index);
        for (i, a) in self.anims.iter_mut().enumerate() {
            a.grown = i == index;
        }
        if scroll && self.selected.is_some() {
            self.keep_in_view(index);
            self.clamp_view();
        }
    }

    fn notify(view: &FrameView<'_>, index: usize) -> Option<Notify> {
        Some(Notify::Selected {
            id: view.id,
            index: u32::try_from(index).ok()?,
        })
    }

    /// The select's scroll: a card outside `[0.1, 0.9]` goes to the place of the
    /// second (or the third-last) visible card.
    fn keep_in_view(&mut self, index: usize) {
        let n = self.len();
        let v = self.params.visible;
        let view = self.view[0];
        let Some(first) = (0..n).find(|&i| (0.0..=1.0).contains(&card_t(i, n, v, view))) else {
            return;
        };
        let t_sel = card_t(self.pos(index), n, v, view);
        let anchor = if t_sel > KEEP_IN[1] {
            first.saturating_add(v).saturating_sub(3)
        } else if t_sel < KEEP_IN[0] {
            first.saturating_add(1)
        } else {
            return;
        };
        self.target = view - (t_sel - card_t(anchor, n, v, view));
    }

    /// The view's clamp: `±lim`, or held at 0.
    fn clamp_view(&mut self) {
        let Some(lim) = view_limit(self.len(), self.params.visible) else {
            self.view[0] = 0.0;
            self.target = 0.0;
            return;
        };
        if !(-lim..=lim).contains(&self.view[0]) {
            let v = self.view[0].clamp(-lim, lim);
            self.view[0] = v;
            self.target = v;
        }
    }

    /// Paints the drawn cards, far first: frame (lit, then specular), face
    /// (`face` decides its art), text, glow on the selection, the frame's
    /// front parts. Clipped by the caller.
    pub fn paint(
        &self,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        places: &[CardPlace],
        face: &mut dyn FnMut(&CardPlace, &mut Resources) -> FaceArt,
    ) {
        let scale = view.scale;
        let frame = view.rect;
        let camera = SelectCamera::new([frame.w, frame.h], &self.params);
        let texel = res
            .pixels(ART_FRAME)
            .and_then(|img| match img.rgba.get(..3) {
                Some(&[r, g, b]) => Some([r, g, b]),
                _ => None,
            })
            .unwrap_or(FRAME_TEXEL);
        let white = res.white();
        let specular = (!places.is_empty()).then(|| {
            *self.specular.borrow_mut().get_or_insert_with(|| {
                let size = u32::from(SPECULAR_SIZE);
                res.register([size, size], Arc::from(specular_texture()))
            })
        });
        for p in places {
            let geometry = frame_geometry(&self.frame_mesh, p, frame, &camera, scale);
            let [behind, between, front] = frame_meshes(&geometry, texel, &self.light, white);
            let [spec_behind, spec_between, spec_front] =
                specular.map_or_default(|tex| specular_meshes(&geometry, tex));
            out.push_mesh(behind, Blend::Opaque);
            out.push_mesh(spec_behind, Blend::Add);
            let quad = |tex, uv, colour| face_mesh(p, frame, &camera, scale, tex, uv, colour);
            match face(p, res) {
                FaceArt::Scene(id, tex, size) => {
                    let uv = skin::image_uv([0, 0], size, size);
                    // Registers the target (its one entry) with an empty
                    // quad at the face's centre; the face is the projected quad.
                    let (cx, cy) = (p.face.x + p.face.w * 0.5, p.face.y + p.face.h * 0.5);
                    let c = scale.to_device(Rect::new(cx, cy, 0.0, 0.0));
                    out.push_scene_texture(id, tex, size, c, uv, [255; 4], Blend::Opaque);
                    out.push_mesh(quad(tex, uv, [255; 4]), Blend::Opaque);
                }
                FaceArt::Image(tex, uv, blend) => out.push_mesh(quad(tex, uv, [255; 4]), blend),
                FaceArt::Solid => out.push_mesh(
                    quad(white, [0.0, 0.0, 1.0, 1.0], PLACEHOLDER_COLOUR),
                    Blend::Opaque,
                ),
            }
            out.push_mesh(between, Blend::Opaque);
            out.push_mesh(spec_between, Blend::Add);
            self.paint_label(view, out, res, p, &camera);
            // The selected card carries its selection glow.
            if p.selected
                && let Some((tex, _)) = res.image(ART_SELECTION)
            {
                let phase = self.anims.get(p.index).map_or(0.0, |a| a.phase);
                let glow = selection_glow(p, frame, &camera, scale, phase, tex);
                out.push_mesh(glow, Blend::Add);
            }
            out.push_mesh(front, Blend::Opaque);
            out.push_mesh(spec_front, Blend::Add);
        }
    }

    /// Card `p`'s text: laid out flat at the frame's text size in the card-pixel rect
    /// ([`card_pixels`]), then each band vertex carried onto the card (card units per frame unit =
    /// `card / card_pixels`) through its pose.
    fn paint_label(
        &self,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        p: &CardPlace,
        camera: &SelectCamera,
    ) {
        let Some(label) = self.label(p.index) else {
            return;
        };
        let Some((now, generation)) = label.text.resolve(res) else {
            return;
        };
        let scale = view.scale;
        let [wu, hu] = card_pixels(view.rect.w, camera, self.params.divisor);
        let colour = if self.is_enabled(p.index) {
            TEXT_ENABLED
        } else {
            TEXT_DISABLED
        };
        let along = if label.vertical { hu } else { wu };
        // Each card's text at its own origin. No glyph band needs it:
        // `text::BandKey` holds the text.
        let ox = idx_f32(p.index) * LABEL_ORIGIN_STRIDE;
        let req = TextRequest {
            text: now.rich(),
            rect: Rect::new(ox, 0.0, along.max(1.0), hu.max(wu)),
            style: CARD_TEXT_STYLE,
            extra_effects: 0,
            colour: Some(colour),
            flags: LayoutFlags(LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        let [w, h] = text::measure(res, &req, scale);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let mut flat = DrawList::new(DeviceRect {
            x: -1.0e6,
            y: -1.0e6,
            w: 2.0e6,
            h: 2.0e6,
        });
        text::text(&mut flat, res, &req, scale);
        let origin = scale.to_device(Rect::new(ox, 0.0, 0.0, 0.0));
        let unit = scale.to_device(Rect::new(0.0, 0.0, 1.0, 1.0));
        let per = [unit.w.max(1e-6), unit.h.max(1e-6)];
        // World units per frame unit: the face over its pixels.
        let [fx, fy] = camera.face_half().map(|h| h * 2.0);
        let k = [fx / wu.max(1e-3), fy / hu.max(1e-3)];
        let frame = view.rect;
        let onto = |d: Pos2| {
            // Text-local frame units: `tx` along the reading, `ty` up from its
            // bottom.
            let tx = (d.x - origin.x) / per[0];
            let ty = h - (d.y - origin.y) / per[1];
            let card = if label.vertical {
                [
                    (TEXT_INSET * wu - ty) * k[0],
                    (-TEXT_INSET * hu + tx) * k[1],
                ]
            } else {
                [(tx - w * 0.5) * k[0], (-TEXT_INSET * hu + ty) * k[1]]
            };
            card_point(p, frame, camera, scale, [card[0], card[1], FACE_Z])
        };
        for draw in flat.into_draws() {
            let mut mesh = draw.mesh;
            for v in &mut mesh.vertices {
                v.pos = onto(v.pos);
            }
            out.push_mesh(mesh, draw.blend);
        }
    }

    /// `Control::event`: a press on an enabled card selects it: its sound, the card grown and the
    /// scroll into `[0.1, 0.9]` (only a TOUCH press skips the scroll, so a mouse press scrolls). A
    /// press on a disabled card selects nothing. A drag selects nothing.
    pub fn on_event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if !view.enabled {
            return None;
        }
        let FrameEvent::Press(p) = ev else {
            return None;
        };
        let abs = [view.rect.x + p[0], view.rect.y + p[1]];
        let i = self.hit(view.rect, abs)?;
        if !self.is_enabled(i) {
            return None;
        }
        self.user_select(i, true);
        Self::notify(view, i)
    }

    /// `Control::button`: a double click on a card activates it.
    pub fn on_button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        if !view.enabled || ev.button != MouseButton::Primary || !ev.pressed || !ev.double {
            return None;
        }
        let abs = [view.rect.x + ev.pos[0], view.rect.y + ev.pos[1]];
        // Activation needs an enabled card too.
        let i = self.hit(view.rect, abs).filter(|&i| self.is_enabled(i))?;
        self.events.push(RingEvent::Activated(i));
        Some(Notify::Activated(view.id))
    }

    /// `Control::key`: `0x1c` Down / `0x1d` Left previous, `0x1e` Right / `0x1f` Up next.
    pub fn on_key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        if !ev.pressed || !view.enabled {
            return KeyOutcome::Ignored;
        }
        let delta = match ev.key {
            UiKey::Left | UiKey::Down => -1,
            UiKey::Right | UiKey::Up => 1,
            _ => return KeyOutcome::Ignored,
        };
        let n = self.step(delta).and_then(|i| Self::notify(view, i));
        KeyOutcome::Consumed(n)
    }

    /// `Control::wheel`: scrolls the view only, while settled.
    pub fn on_wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        if !view.enabled || !delta.is_finite() {
            return false;
        }
        if self.settled() {
            // Wheel down stands in for wheel right.
            let v = self.view[0] + -delta * (WHEEL_RATE / idx_f32(self.params.visible));
            self.view = [v, 0.0];
            self.target = v;
            self.clamp_view();
        }
        true
    }

    /// `Control::advance`: one frame.
    pub fn on_advance(&mut self, view: &FrameView<'_>, dt: f32) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        // The view springs from the first frame; only the intro clock waits for the third.
        let (held, for_now) = self.intro_held;
        if held && for_now < INTRO_HOLD_MAX {
            self.intro_held.1 = for_now + dt;
        } else {
            self.intro(dt);
        }
        ease(&mut self.view, self.target, VIEW_SMOOTH, dt);
        // Hover scroll at the frame's outer eighths, only while settled.
        let visible = self.params.visible;
        if let Some(p) = view.pointer.filter(|_| view.enabled)
            && self.settled()
            && view.rect.w > 0.0
        {
            let x = (p[0] - view.rect.x) / (view.rect.w * 0.5) - 1.0;
            let rate = HOVER_RATE / idx_f32(visible);
            let dv = if x < -HOVER_EDGE {
                let k = (-HOVER_EDGE - x) * 4.0;
                k * k * dt * rate
            } else if x > HOVER_EDGE {
                let k = (x - HOVER_EDGE) * 4.0;
                -k * k * dt * rate
            } else {
                0.0
            };
            if dv != 0.0 {
                let v = self.view[0] + dv;
                self.view[0] = v;
                self.target = v;
            }
        }
        self.clamp_view();
        let hits = view
            .pointer
            .filter(|_| view.enabled)
            .map_or_default(|p| self.hits(view.rect, p));
        self.hovered = hits.iter().copied().min();
        // Drawn cards only (`0 ≤ t ≤ 1`).
        let n = self.len();
        let first_prepare = self.intro_stage == 1;
        for i in 0..n {
            if !(0.0..=1.0).contains(&card_t(self.pos(i), n, visible, self.view[0])) {
                continue;
            }
            let goal = self.scale_goal(i);
            // Hovered: under the pointer (each card tested), or the selection.
            let lit = hits.contains(&i) || self.selected == Some(i);
            if let Some(a) = self.anims.get_mut(i) {
                ease(&mut a.scale, goal, SCALE_SMOOTH, dt);
                a.phase = (a.phase + dt * SELECTION_SCROLL).rem_euclid(1.0);
                if a.lit != lit {
                    a.lit = lit;
                    if !first_prepare {
                        self.sounds.push(UiSound {
                            file_id: SOUND_HOVER,
                        });
                    }
                }
            }
        }
    }

    /// `Control::next_tick`: while anything springs, flips, glows or is
    /// hovered.
    pub fn next_tick(&self) -> Option<f32> {
        let scaling = self.anims.iter().enumerate().any(|(i, a)| {
            (a.scale[0] - self.scale_goal(i)).abs() > 1e-3 || a.scale[1].abs() > 1e-3
        });
        let flipping = self
            .anims
            .iter()
            .any(|a| !a.flipping || (a.flip[0] - 1.0).abs() > 1e-3);
        let moving = !self.settled() || self.view[1].abs() > 1e-4;
        // The selected card's glow scrolls for as long as it is shown.
        let glowing = self.selected.is_some();
        (scaling || flipping || moving || glowing || self.hovered.is_some()).then_some(0.0)
    }

    /// `Control::take_sounds`.
    pub fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }
}

/// The text style of card text, in the colour [`TEXT_ENABLED`] / [`TEXT_DISABLED`].
pub const CARD_TEXT_STYLE: u32 = 9;

/// The greying of a card whose chapter mask is 0: hue 0, saturation 0.3, lightness 0.8
/// (`M = Rᵀ · diag(s, s, l) · R` about the grey axis): each texel becomes
/// `0.8 · grey + 0.3 · (c − grey)`, `grey` the channel mean. Alpha is kept. Exact on the grey axis,
/// so channel order does not matter here (hue 0).
pub fn greyed_texels(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        let &[red, green, blue, alpha] = px;
        let rgb = [red, green, blue].map(f32::from);
        let grey = (rgb[0] + rgb[1] + rgb[2]) / 3.0;
        out.extend(rgb.map(|v| unit_byte(0.8 * grey + 0.3 * (v - grey))));
        out.push(alpha);
    }
    out
}

/// Eden's image ids for greyed card art: this plus the art's file id.
pub const GREYED_IMAGE_BASE: u32 = 0xe000_0000;

/// `file_id`'s texels greyed by [`greyed_texels`], held by `res` as the image
/// [`GREYED_IMAGE_BASE`]` + file_id`, so every carousel showing the card (a
/// revisit of the page included) shares one texture; `None` while the art is
/// unavailable.
pub fn greyed_image(res: &mut Resources, file_id: u32) -> Option<(TextureRef, [u32; 2])> {
    let key = GREYED_IMAGE_BASE.saturating_add(file_id);
    if !res.image_known(key) {
        let img = res.pixels(file_id)?;
        res.insert_image(eden_client::ui_art::UiImage {
            file_id: key,
            width: img.width,
            height: img.height,
            rgba: Arc::from(greyed_texels(&img.rgba)),
        });
    }
    res.image(key)
}

/// Card text layout origins are this far apart per card, frame units (far
/// wider than any card text). Eden-only: the client builds each card's text
/// in its own card-pixel rect.
const LABEL_ORIGIN_STRIDE: Unit = 4096.0;

pub(crate) fn idx_f32(i: usize) -> f32 {
    // Card counts are small: exact in f32.
    #[expect(clippy::cast_precision_loss, reason = "see above")]
    let f = i as f32;
    f
}

#[cfg(test)]
#[allow(clippy::float_cmp)] // exact constants
mod tests;
