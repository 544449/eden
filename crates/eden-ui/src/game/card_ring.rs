//! The character-select Selector ring (the character selector over the card select). The carousel
//! itself is [`super::card_select`], extracted so the character-creation pages share it.
//!
//! The `Selector` frame (form `[UiCharSelect]` `0,480 1024×288 lrb`) draws the arrow strip and owns
//! the card carousel. The carousel's own rules are [`super::card_select`]'s:
//!
//! - Cards `0.4 × 0.4`, depth 0 → 1, `1.0`, 8 visible ([`CardSelectParams::RING`]).
//! - Arrow strip: `fileId 200570`, three quads over the top 256 units (502 each side, the
//!   middle stretched).
//! - Face placeholder `fileId 164398` (silhouette).
//! - Empty slots are cards: the list is padded to the capacity; an empty card is a whole card
//!   with the silhouette face and no render (a double-click is Create, the screen's).
//!   Selecting one grows it but leaves NO selection: no gold band, no scroll, and the next key
//!   starts from an end.
//!
//! Eden divergences (the carousel's are in [`super::card_select`]):
//! - **The frame is lit by the backdrop chapter's light** ([`FrameLight`]),
//!   as the client's per-vertex light of the chapter's global zone.
//! - **Targets per roster index**, not the client's pooled 8
//!   (`viewport::card_scene`); at most [`viewport::CARD_TARGETS`] are live.
//! - The sounds are queued ([`Control::take_sounds`]);
//!   nothing plays them yet.
//! - **No name on the card.** The character selector shows none.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use eden_client::PregameCharacters;
use eden_client::ui_card_mesh::CardFrameMesh;

pub use super::card_select::{
    ART_FRAME, ART_SELECTION, BONE_INSET, CARD_INNER, CardPlace, CardPose, CardSelect,
    CardSelectParams, EYE_Z, FACE_Z, FLIP_SMOOTH, FLIP_STAGGER, FRAME_TEXEL, FaceArt, FrameLight,
    GLOW_Z, HOVER_EDGE, HOVER_RATE, KEEP_IN, MIN_VISIBLE_CARDS, PLACEHOLDER_COLOUR, RingEvent,
    SCALE_HOVERED, SCALE_SELECTED, SCALE_SMOOTH, SELECTION_BAND, SELECTION_SCROLL, SOUND_HOVER,
    SOUND_INTRO, SOUND_SELECT, SPECULAR_SIZE, SelectCamera, VIEW_SMOOTH, WHEEL_RATE, card_t,
    parametric_frame, project_card, specular_texture, spline, spline_points, view_limit,
};
use super::scale::{Rect, Unit};
use super::skin;
use super::tree::{
    control::Control, control::FrameView, input::ButtonEvent, input::FrameEvent, input::KeyEvent,
    input::KeyOutcome, input::Notify,
};
use super::viewport::{self, CARD_TARGETS, CARD_TEXELS};
use super::{Blend, DrawList, Resources, TextureRef, UiSound};

/// The arrow strip.
pub const ART_ARROWS: u32 = 200_570;
/// Each end quad of the strip is this wide, frame units (the strip).
pub const ARROW_WIDTH: Unit = 502.0;
/// The strip covers the top this many units of the frame (the art's 256).
pub const ARROW_HEIGHT: Unit = 256.0;
/// The face placeholder: a silhouette. The client shows it on empty slots, on every card while
/// there are no render targets, and on a character card only before its first drawn prepare. Eden
/// shows it on a character card until that card's build lands: a divergence.
pub const ART_PLACEHOLDER: u32 = 164_398;
/// The visible-card count as the character selector creates it.
pub const VISIBLE_CARDS: usize = CardSelectParams::RING.visible;
/// Card width and height, spline (world) units.
pub const CARD_SIZE: f32 = CardSelectParams::RING.card[0];

/// The ring control: the character selector's strip and roster over a
/// [`CardSelect`] carousel.
#[derive(Debug)]
pub struct CardRing {
    roster: Arc<PregameCharacters>,
    /// The carousel (the card select).
    pub(crate) sel: CardSelect,
    /// Push the card render targets (off: the placeholder only).
    faces_live: bool,
    /// Live render targets by roster index, for freeing (written in `draw`).
    live: RefCell<BTreeMap<usize, TextureRef>>,
    /// The slot capacity ([`Self::set_capacity`]); 0 = no empty cards.
    capacity: usize,
}

impl CardRing {
    /// A ring over `roster` with `selected` (clamped; always `None` for an
    /// empty roster). The view starts at 0 and glides the selection into
    /// `[0.1, 0.9]`; [`Self::finish_intro`]
    /// settles it.
    pub fn new(roster: Arc<PregameCharacters>, selected: Option<usize>) -> Self {
        let n = roster.characters().len();
        let mut ring = Self {
            roster,
            sel: CardSelect::new(CardSelectParams::RING, n),
            faces_live: false,
            live: RefCell::new(BTreeMap::new()),
            capacity: 0,
        };
        if let Some(s) = selected.filter(|_| n > 0) {
            // Selected right after the build: the view starts at 0 and glides.
            ring.select(s.min(n.saturating_sub(1)), true);
        }
        ring
    }

    /// Sets `visibleCards`, raised to [`MIN_VISIBLE_CARDS`].
    #[must_use]
    pub fn with_visible_cards(mut self, visible: usize) -> Self {
        self.sel.set_visible_cards(visible);
        self
    }

    /// Whether the card faces sample their render targets
    /// ([`viewport::card_scene`]). Off (the default), every face draws the
    /// placeholder: turn it on once the composition root binds the targets.
    pub fn set_faces_live(&mut self, live: bool) {
        self.faces_live = live;
    }

    /// The card frame geoset read from the exe (`CardFrameMesh::open`). An
    /// empty mesh selects [`parametric_frame`], a deviation.
    pub fn set_frame_mesh(&mut self, mesh: CardFrameMesh) {
        self.sel.set_frame_mesh(mesh);
    }

    /// The frame geoset in use.
    pub fn frame_mesh(&self) -> &CardFrameMesh {
        self.sel.frame_mesh()
    }

    /// The backdrop's light on the frames ([`FrameLight::for_chapter_pref`]);
    /// Ch4's until set, the demo's backdrop.
    pub fn set_light(&mut self, light: FrameLight) {
        self.sel.set_light(light);
    }

    /// The light on the frames.
    pub fn light(&self) -> &FrameLight {
        self.sel.light()
    }

    /// Whether the faces sample their render targets ([`Self::set_faces_live`]).
    pub fn faces_live(&self) -> bool {
        self.faces_live
    }

    /// Ends the intro: every card upright now, the view at its target (the
    /// glide plays during the flip-in), the selection lit, and no sound
    /// queued for any of it (for a screenshot or a test).
    pub fn finish_intro(&mut self) {
        self.sel.finish_intro();
    }

    /// Replaces the roster: the selection keeps its index, clamped; `None` stays `None`, and so
    /// does an empty roster. Programmatic: no notify. Every card flips in again: the cards are
    /// cleared and added anew, each with a fresh 0 → 1 ease, and the intro clock is not touched, so
    /// they flip together.
    pub fn set_roster(&mut self, roster: Arc<PregameCharacters>) {
        self.roster = roster;
        self.rebuild();
    }

    /// Sets the slot capacity (the list is padded to it): the ring holds `max(slots, characters)`
    /// cards, and card `i ≥ characters` is an empty slot. An empty card is a whole card (frame,
    /// light, flip-in) with the silhouette face ([`ART_PLACEHOLDER`]) and no render target. The
    /// player can select it ([`RingEvent::Selected`]): it grows ([`Self::grown`]) but the ring is
    /// left with no selection, so no gold band and no scroll. Every index the ring speaks is a card
    /// index; below the character count it is the roster index. A change of the card count rebuilds
    /// the cards as [`Self::set_roster`] does.
    pub fn set_capacity(&mut self, slots: usize) {
        let before = self.len();
        self.capacity = slots;
        if self.len() != before {
            self.rebuild();
        }
    }

    /// The number of cards: characters and empty slots.
    pub fn card_count(&self) -> usize {
        self.len()
    }

    /// Whether card `i` is an empty slot ([`Self::set_capacity`]).
    pub fn is_empty_slot(&self, i: usize) -> bool {
        self.sel.is_hollow(i)
    }

    /// Clear and re-add: fresh cards in the card order (none grown), the selection kept and clamped
    /// (`None` with no cards, and `None` stays `None`), the view kept.
    fn rebuild(&mut self) {
        let n = self.len();
        self.sel.rebuild(n);
        self.sel.set_hollow_from(self.roster.characters().len());
    }

    /// The roster.
    pub fn roster(&self) -> &Arc<PregameCharacters> {
        &self.roster
    }

    /// Sets the display order (the Sort droplist sorts, then re-creates the cards):
    /// `order[position]` is a roster index. Anything but a permutation of `0..n` restores the
    /// roster order. Everything else still speaks roster indices: the selection (kept),
    /// [`CardPlace::index`], events, faces. The view is kept and the selection glides into
    /// `[0.1, 0.9]`, and every card flips in again, as after [`Self::set_roster`]. Programmatic: no
    /// notify, no sound.
    pub fn set_order(&mut self, order: Vec<usize>) {
        self.sel.set_order(order);
    }

    /// [`Self::set_order`] without the flip ([`CardSelect::reorder`]).
    pub fn reorder(&mut self, order: Vec<usize>) {
        self.sel.reorder(order);
    }

    /// [`CardSelect::hold_intro`].
    pub fn hold_intro(&mut self, held: bool) {
        self.sel.hold_intro(held);
    }

    /// The display order ([`Self::set_order`]): `order()[position]` is a
    /// roster index.
    pub fn order(&self) -> &[usize] {
        self.sel.order()
    }

    /// The selected card. `None` after the player selects an empty slot
    /// ([`Self::grown`] has that card).
    pub fn selected(&self) -> Option<usize> {
        self.sel.selected()
    }

    /// The card the player selected last (the grown one, scale [`SCALE_SELECTED`]): set only by a
    /// press or a key, never by [`Self::select`]; a rebuild's fresh cards have none.
    pub fn grown(&self) -> Option<usize> {
        self.sel.grown()
    }

    /// Clears the selection: no scroll; the grown card stays grown. The next arrow key starts from
    /// an end.
    pub fn clear_selection(&mut self) {
        self.sel.clear_selection();
    }

    /// `visibleCards`.
    pub fn visible_cards(&self) -> usize {
        self.sel.visible_cards()
    }

    /// The view, spline units.
    pub fn view_pos(&self) -> f32 {
        self.sel.view_pos()
    }

    /// The parent's select: selects `index` (ignored out of range) and scrolls it into
    /// `[0.1, 0.9]`, gliding when `animate`. No notify, no sound, the card does not grow. An empty
    /// slot clears the selection instead ([`Self::clear_selection`]): the selection is by name, and
    /// an empty slot has none.
    pub fn select(&mut self, index: usize, animate: bool) {
        self.sel.select(index, animate);
    }

    /// An arrow key: `delta` cards on in the display order, wrapping; queues the selection. Returns
    /// its roster index.
    pub fn step(&mut self, delta: i32) -> Option<usize> {
        self.sel.step(delta)
    }

    /// The events since the last call, oldest first.
    pub fn take_events(&mut self) -> Vec<RingEvent> {
        self.sel.take_events()
    }

    /// The drawn cards for a ring frame at `frame` (absolute frame units),
    /// in paint order: far first.
    pub fn places(&self, frame: Rect) -> Vec<CardPlace> {
        self.sel.places(frame)
    }

    /// The nearest card under `p` (absolute frame units).
    pub fn hit(&self, frame: Rect, p: [Unit; 2]) -> Option<usize> {
        self.sel.hit(frame, p)
    }

    fn len(&self) -> usize {
        self.roster.characters().len().max(self.capacity)
    }

    fn paint(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let scale = view.scale;
        let frame = view.rect;
        if let Some((tex, _)) = res.image(ART_ARROWS) {
            for (rect, uv) in arrow_quads(frame) {
                out.push_quad(scale.to_device(rect), uv, tex, [255; 4], Blend::Alpha);
            }
        }
        let places = self.places(frame);
        let mut live = BTreeMap::new();
        if self.faces_live {
            // At most CARD_TARGETS, nearest the centre first; an empty slot
            // keeps its silhouette and takes none.
            let mut by_centre: Vec<&CardPlace> = places
                .iter()
                .filter(|p| !self.is_empty_slot(p.index))
                .collect();
            by_centre.sort_by(|a, b| (a.t - 0.5).abs().total_cmp(&(b.t - 0.5).abs()));
            for p in by_centre.into_iter().take(CARD_TARGETS) {
                if let Some(id) = viewport::card_scene(p.index) {
                    live.insert(p.index, (id, res.scene_texture(id, CARD_TEXELS)));
                }
            }
        }
        self.sel.paint(
            view,
            out,
            res,
            &places,
            &mut |p, res| match live.get(&p.index) {
                Some(&(id, tex)) => FaceArt::Scene(id, tex, CARD_TEXELS),
                None => match res.image(ART_PLACEHOLDER) {
                    Some((tex, size)) => {
                        FaceArt::Image(tex, skin::image_uv([0, 0], size, size), Blend::Opaque)
                    }
                    None => FaceArt::Solid,
                },
            },
        );
        // Free the targets of cards that left the drawn set.
        let mut was = self.live.borrow_mut();
        for (index, tex) in was.iter() {
            if !live.contains_key(index) {
                res.free(*tex);
            }
        }
        *was = live.into_iter().map(|(i, (_, tex))| (i, tex)).collect();
    }
}

/// The arrow strip: three quads over the frame's top [`ARROW_HEIGHT`] units — the art's left 502
/// texels, its last column stretched across the middle, and the art mirrored on the right. A frame
/// narrower than `2 × 502` splits at its centre (the client's `u = (w/2)/502`).
pub fn arrow_quads(frame: Rect) -> [(Rect, [f32; 4]); 3] {
    let (mut edge, mut u_edge, mut right_start) =
        (ARROW_WIDTH, 0.980_468_75, frame.w - ARROW_WIDTH);
    if right_start < ARROW_WIDTH {
        edge = frame.w * 0.5;
        u_edge = edge / ARROW_WIDTH;
        right_start = edge;
    }
    let (v0, v1) = (1.0 / 512.0, 0.998_046_9);
    let u0 = 1.0 / 1024.0;
    let y = frame.y;
    [
        (
            Rect::new(frame.x, y, edge, ARROW_HEIGHT),
            [u0, v0, u_edge, v1],
        ),
        (
            Rect::new(
                frame.x + edge,
                y,
                (right_start - edge).max(0.0),
                ARROW_HEIGHT,
            ),
            [u_edge, v0, u_edge, v1],
        ),
        (
            Rect::new(
                frame.x + right_start,
                y,
                frame.w - right_start,
                ARROW_HEIGHT,
            ),
            [u_edge, v0, 0.0, v1],
        ),
    ]
}

impl Control for CardRing {
    fn kind(&self) -> &'static str {
        "card_ring"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let clip = view.scale.to_device(view.rect.intersect(view.clip));
        out.with_clip(clip, |out| self.paint(view, out, res));
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.sel.on_event(view, ev)
    }

    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        self.sel.on_button(view, ev)
    }

    fn focusable(&self) -> bool {
        true
    }

    fn key(&mut self, view: &FrameView<'_>, ev: KeyEvent) -> KeyOutcome {
        self.sel.on_key(view, ev)
    }

    fn focus_is_navigation(&self) -> bool {
        true
    }

    fn wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        self.sel.on_wheel(view, delta)
    }

    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        self.sel.on_advance(view, dt);
        None
    }

    fn next_tick(&self) -> Option<f32> {
        self.sel.next_tick()
    }

    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        self.sel.take_sounds(out);
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, clippy::indexing_slicing)] // exact constants; fixed test vectors
mod tests;
