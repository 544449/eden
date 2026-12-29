//! A card select whose card faces are art (the creation screens' card pages: the
//! character type, Campaign, Profession, Sex), over the shared carousel
//! ([`crate::game::card_select`]).
//!
//! Each card has its art (a material over one texture, op 0 or 1, and its UV
//! rect), an enabled flag and its text. A disabled card's texture is greyed
//! once ([`crate::game::card_select::greyed_texels`]).

use super::super::super::card_select::{
    CardLabel, CardSelect, CardSelectParams, FaceArt, RingEvent, greyed_image,
};
use super::super::super::text::LabelText;
use super::super::super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameView, KeyEvent, KeyOutcome, Notify,
    Resources, UiSound, ViewportId,
};

/// One card: `0x56`'s art and enabled flag, `0x5f`'s text.
#[derive(Clone, Debug)]
pub struct ArtCard {
    /// The face's texture, `None` for none drawn (a flat placeholder).
    pub art: Option<u32>,
    /// The material's UV rect `[u0, v0, u1, v1]`.
    pub uv: [f32; 4],
    /// The texture op: 0 [`Blend::Opaque`] or 1 [`Blend::CutOut`].
    pub blend: Blend,
    /// Card flag 2.
    pub enabled: bool,
    /// Its text, a client string.
    pub text: Option<u32>,
    /// Card flag `0x10`: the text runs up the card.
    pub vertical: bool,
    /// A rendered face instead of the art (the composition root renders a
    /// character into this scene's target), e.g. the Sex page's starter-clothed
    /// bodies, and the target's texels.
    pub scene: Option<(ViewportId, [u32; 2])>,
}

impl ArtCard {
    /// An enabled card of `art` over its whole UV, op 0, labelled `text`.
    pub const fn new(art: Option<u32>, text: Option<u32>) -> Self {
        Self {
            art,
            uv: [0.0, 0.0, 1.0, 1.0],
            blend: Blend::Opaque,
            enabled: true,
            text,
            vertical: false,
            scene: None,
        }
    }
}

/// The card carousel of a creation page.
#[derive(Debug)]
pub struct ArtCards {
    sel: CardSelect,
    cards: Vec<ArtCard>,
}

impl ArtCards {
    /// A carousel with `params` over `cards`, nothing selected.
    pub fn new(params: CardSelectParams, cards: Vec<ArtCard>) -> Self {
        let mut sel = CardSelect::new(params, cards.len());
        for (i, c) in cards.iter().enumerate() {
            sel.set_enabled(i, c.enabled);
            sel.set_label(
                i,
                c.text.map(|id| CardLabel {
                    text: LabelText::client(id),
                    vertical: c.vertical,
                }),
            );
        }
        Self { sel, cards }
    }

    /// The carousel.
    pub fn select_ref(&self) -> &CardSelect {
        &self.sel
    }

    /// The carousel, mutable (`0x5d`, the intro, the frame mesh, the light).
    pub fn select_mut(&mut self) -> &mut CardSelect {
        &mut self.sel
    }

    /// The cards.
    pub fn cards(&self) -> &[ArtCard] {
        &self.cards
    }

    /// The selected card.
    pub fn selected(&self) -> Option<usize> {
        self.sel.selected()
    }

    /// `0x5d`: select card `i` (programmatic: no sound, no event).
    pub fn select(&mut self, i: usize, animate: bool) {
        self.sel.select(i, animate);
    }

    /// The player's selections and activations since the last call.
    pub fn take_events(&mut self) -> Vec<RingEvent> {
        self.sel.take_events()
    }

    fn face(&self, i: usize, res: &mut Resources) -> FaceArt {
        let Some(card) = self.cards.get(i) else {
            return FaceArt::Solid;
        };
        if let Some((id, size)) = card.scene {
            return FaceArt::Scene(id, res.scene_texture(id, size), size);
        }
        let Some(art) = card.art else {
            return FaceArt::Solid;
        };
        let tex = if card.enabled {
            res.image(art)
        } else {
            greyed_image(res, art)
        };
        tex.map_or(FaceArt::Solid, |(tex, _)| {
            FaceArt::Image(tex, card.uv, card.blend)
        })
    }
}

impl Control for ArtCards {
    fn kind(&self) -> &'static str {
        "card_select"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let clip = view.scale.to_device(view.rect.intersect(view.clip));
        out.with_clip(clip, |out| {
            let places = self.sel.places(view.rect);
            self.sel.paint(view, out, res, &places, &mut |p, res| {
                self.face(p.index, res)
            });
        });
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
