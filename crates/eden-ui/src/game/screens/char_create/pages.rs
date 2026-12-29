//! The Campaign, Profession and Sex pages: each a page frame holding one card select
//! ([`ArtCards`]), the Profession page also its description.
//!
//! | Here | Client |
//! |---|---|
//! | [`chapter_cards`] | the campaign cards |
//! | [`profession_cards`] | the profession cards |
//! | [`DescriptionBox`] | the description over the tip skin |
//! | [`sex_cards`] | the Sex cards |
//!
//! - Campaign: cards 0.5 × 0.5, depth 0..0.5, 5 visible; chapters 1..3, enabled
//!   by bit `1 << chapter` of the chapter mask, labelled with the campaign's
//!   name (`0xa375`, `0xa376`, `0xa377`); the initial pick is 2 if Nightfall is
//!   available, else 1 if Factions is, else 0, then the chapter is `pick + 1`.
//! - Profession: cards 0.333 × 1.3, depth 0..0.989, 8 visible for Prophecies,
//!   else 10; one card per available profession 1..10, UV
//!   `(0, 0)–(0.8984375, 0.8769531)`, text the profession's name, vertical.
//! - Sex: cards 0.4 × 0.8, depth −0.2..0, 4 visible; "Male" `0x1a5`, "Female"
//!   `0x1a4`; the context's sex selected.
//!
//! The Sex cards are 256 × 512 renders of each sex over its background; the shell
//! owns the camera. The page frames draw nothing.

use eden_client::profession_string_id;
use eden_client::ui_card_mesh::CardFrameMesh;
use eden_client::ui_strings::StringKey;

use super::super::super::card_select::CardSelectParams;
use super::super::super::layout::frame_flags;
use super::super::super::measure::{self, Measure};
use super::super::super::strings::{TextSlot, shown};
use super::super::super::text::{self, LayoutFlags, TextRequest};
use super::super::super::widgets::tooltip;
use super::super::super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource,
    Tree, UiScale, Unit,
};
use eden_client::ui_forms::UiForms;

use super::super::{PregameEvent, PregameModel};
use super::cards::{ArtCard, ArtCards};
use super::context::{CreateContext, CreateState};
use super::{CharCreateScreen, click};

/// The Campaign page's card select.
pub const CHAPTER_PARAMS: CardSelectParams = CardSelectParams {
    card: [0.5, 0.5],
    depth: [0.0, 0.5],
    divisor: 1.0,
    visible: 5,
};

/// The Sex page's card select.
pub const SEX_PARAMS: CardSelectParams = CardSelectParams {
    card: [0.4, 0.8],
    depth: [-0.2, 0.0],
    divisor: 1.0,
    visible: 4,
};

/// The Profession page's card select for `chapter`: 8 cards visible for
/// Prophecies, else 10.
pub fn profession_params(chapter: u8) -> CardSelectParams {
    CardSelectParams {
        card: [f32::from_bits(0x3eaa_7a04), 1.3],
        depth: [0.0, f32::from_bits(0x3f7d_2e62)],
        divisor: 1.0,
        visible: if chapter == 1 { 8 } else { 10 },
    }
}

/// The campaign cards' art, chapters 1..3.
pub const CHAPTER_ART: [u32; 3] = [164_429, 164_431, 205_456];
/// The campaign names, chapters 1..3.
pub const CHAPTER_NAMES: [u32; 3] = [0xa375, 0xa376, 0xa377];
/// Profession card art by profession id (0 unused).
pub const PROFESSION_ART: [u32; 11] = [
    0, 164_455, 164_451, 164_447, 164_449, 164_445, 164_443, 164_441, 164_453, 205_464, 205_462,
];
/// The vertical profession names by profession id.
pub const PROFESSION_VERTICAL: [u32; 11] = [
    0x80a, 0x80b, 0x80c, 0x80d, 0x80e, 0x80f, 0x810, 0x811, 0x812, 0x7b44, 0x86dc,
];
/// The profession description by profession id; its
/// `%str1%` is the profession's name.
pub const PROFESSION_DESC: [u32; 11] = [
    0, 0x1a9, 0x1ac, 0x1ad, 0x1ae, 0x1af, 0x1b0, 0x1aa, 0x1ab, 0x7b3a, 0x7b3b,
];
/// A profession card's UV rect.
pub const PROFESSION_UV: [f32; 4] = [0.0, 0.0, 0.898_437_5, 0.876_953_1];
/// "Male", "Female".
pub const SEX_TEXT: [u32; 2] = [0x1a5, 0x1a4];
/// Each sex card's background, male then female: the render target's first quad, and
/// the card's face until the target exists.
pub const SEX_BACKGROUND: [u32; 2] = [164_467, 164_465];
/// The description's bottom above the page's bottom (y-up 68).
pub const DESCRIPTION_RISE: Unit = 68.0;

/// A page's own frame: draws nothing; its children fill it.
#[derive(Debug, Default)]
pub struct PageFrame;

impl Control for PageFrame {
    fn kind(&self) -> &'static str {
        "page"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// The initial campaign card for a chapter mask: Nightfall, else Factions,
/// else Prophecies (whatever its availability).
pub const fn initial_chapter_card(mask: u8) -> usize {
    if mask & 0x8 != 0 {
        2
    } else if mask & 0x4 != 0 {
        1
    } else {
        0
    }
}

/// The Campaign page's cards for `mask`.
pub fn chapter_cards(mask: u8) -> Vec<ArtCard> {
    CHAPTER_ART
        .iter()
        .zip(CHAPTER_NAMES)
        .zip(1_u8..)
        .map(|((&art, name), chapter)| ArtCard {
            enabled: mask & (1 << chapter) != 0,
            blend: Blend::CutOut,
            ..ArtCard::new(Some(art), Some(name))
        })
        .collect()
}

/// The professions available in `ctx`'s chapter, in card order.
pub fn available_professions(ctx: &CreateContext) -> Vec<u8> {
    (1..=10)
        .filter(|&p| ctx.is_profession_available(p))
        .collect()
}

/// The Profession page's cards for `professions`.
pub fn profession_cards(professions: &[u8]) -> Vec<ArtCard> {
    professions
        .iter()
        .map(|&p| {
            let i = usize::from(p);
            ArtCard {
                uv: PROFESSION_UV,
                vertical: true,
                ..ArtCard::new(
                    PROFESSION_ART.get(i).copied(),
                    PROFESSION_VERTICAL.get(i).copied(),
                )
            }
        })
        .collect()
}

/// The Sex page's cards: each sex's pre-rolled look in its starter
/// clothing, rendered into creation doll scene `sex`
/// ([`super::create_scene`], [`super::SEX_CARD_TEXELS`]), its background until
/// it arrives.
pub fn sex_cards() -> Vec<ArtCard> {
    SEX_TEXT
        .iter()
        .zip(SEX_BACKGROUND)
        .zip(0_usize..)
        .map(|((&text, art), sex)| ArtCard {
            scene: super::create_scene(sex).map(|id| (id, super::SEX_CARD_TEXELS)),
            ..ArtCard::new(Some(art), Some(text))
        })
        .collect()
}

/// Adds a card select of `cards` filling `page`, with `mesh` as its frame and
/// `selected` chosen.
pub fn add_cards(
    tree: &mut Tree,
    page: FrameId,
    params: CardSelectParams,
    cards: Vec<ArtCard>,
    mesh: &CardFrameMesh,
    selected: Option<usize>,
) -> FrameId {
    let mut control = ArtCards::new(params, cards);
    control.select_mut().set_frame_mesh(mesh.clone());
    if let Some(i) = selected {
        control.select(i, false);
    }
    let size = tree.content_size(page);
    let all = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM;
    let id = tree.add_anchored(
        page,
        FrameSpec::new(Rect::new(0.0, 0.0, size[0], size[1]), Box::new(control)),
        all,
    );
    tree.set_identity(id, Some(0), None);
    id
}

/// The profession description: the tip skin under its text (`desc[prof]` with
/// the profession's name), half the page wide, centred, its bottom
/// [`DESCRIPTION_RISE`] above the page's bottom. The text is centred on both
/// axes and wraps.
#[derive(Debug)]
pub struct DescriptionBox {
    text: TextSlot,
}

impl DescriptionBox {
    /// A description of `profession`.
    pub fn new(profession: u8) -> Self {
        Self {
            text: TextSlot::new(description_key(profession)),
        }
    }

    /// Shows `profession`'s.
    pub fn set_profession(&mut self, profession: u8) {
        self.text.set_key(description_key(profession));
    }

    /// The key shown.
    pub fn text_key(&self) -> StringKey {
        self.text.key()
    }
}

/// `desc[prof]` with the profession's name nested as `%str1%`.
pub fn description_key(profession: u8) -> StringKey {
    let desc = PROFESSION_DESC
        .get(usize::from(profession))
        .copied()
        .unwrap_or(0);
    let name = profession_string_id(profession).unwrap_or(0);
    StringKey::nested(desc, &[name]).unwrap_or(StringKey::Id(desc))
}

/// The description's rect in a page at `page`, its text `text_h` high.
pub fn description_rect(page: Rect, text_h: Unit) -> Rect {
    let [_, t, _, b] = tooltip::BORDER;
    let w = page.w * 0.5;
    let h = text_h + t + b;
    Rect::new(
        page.x + (page.w - w) * 0.5,
        page.y + page.h - DESCRIPTION_RISE - h,
        w,
        h,
    )
}

impl DescriptionBox {
    fn request(
        text: &super::super::super::ui_art::RichText,
        rect: Rect,
        id: FrameId,
        generation: u32,
    ) -> TextRequest<'_> {
        TextRequest {
            text,
            rect,
            style: u32::MAX,
            extra_effects: 0,
            colour: None,
            flags: LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE),
            hovered_anchor: None,
            slots: &[],
            frame: id,
            generation,
        }
    }

    /// The text's height when wrapped in `page`'s description width.
    fn text_height(&self, res: &mut Resources, scale: &UiScale, page: Rect) -> Option<Unit> {
        let [l, _, r, _] = tooltip::BORDER;
        let wrap = (page.w * 0.5 - l - r).max(1.0);
        let (now, _) = shown(&self.text, res.strings())?;
        let size = measure::text_size(
            res,
            scale,
            now.rich(),
            &[],
            Measure::wrapped(u32::MAX, wrap),
        );
        Some(size[1])
    }
}

impl Control for DescriptionBox {
    fn kind(&self) -> &'static str {
        "description"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Authored(self.text.key().id())
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(text_h) = self.text_height(res, view.scale, view.rect) else {
            return;
        };
        let rect = description_rect(view.rect, text_h);
        let rect = tooltip::draw_box(out, res, rect, view.scale, [255; 4], None);
        let Some((now, generation)) = shown(&self.text, res.strings()) else {
            return;
        };
        let [l, t, r, b] = tooltip::BORDER;
        let inner = Rect::new(
            rect.x + l,
            rect.y + t,
            (rect.w - l - r).max(0.0),
            (rect.h - t - b).max(0.0),
        );
        let req = Self::request(now.rich(), inner, view.id, generation);
        text::text(out, res, &req, view.scale);
    }
}

/// The card pages' card selects and the description.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageCards {
    /// The Campaign page's card select.
    pub chapter: Option<FrameId>,
    /// The Profession page's card select (rebuilt on a chapter change).
    pub profession: Option<FrameId>,
    /// The profession description.
    pub description: Option<FrameId>,
    /// The Sex page's card select.
    pub sex: Option<FrameId>,
}

impl PageCards {
    /// The card select shown in `state`, if it is a card page.
    pub fn shown_in(&self, state: CreateState) -> Option<FrameId> {
        match state {
            CreateState::Campaign => self.chapter,
            CreateState::Profession => self.profession,
            CreateState::Sex => self.sex,
            _ => None,
        }
    }
}

impl CharCreateScreen {
    /// The card pages' frames.
    pub fn page_cards(&self) -> &PageCards {
        &self.cards
    }

    /// The Profession page's professions, by card index.
    pub fn professions(&self) -> &[u8] {
        &self.professions
    }

    /// Every card page's cards upright at once, the view at rest (a still
    /// picture: a shot page, a test).
    pub fn finish_intros(&self, tree: &mut Tree) {
        for id in [self.cards.chapter, self.cards.profession, self.cards.sex]
            .into_iter()
            .flatten()
        {
            if let Some(cards) = tree.control_mut::<ArtCards>(id) {
                cards.select_mut().finish_intro();
            }
        }
        self.picks().finish_fades(tree);
        self.body().finish_fades(tree);
    }

    /// The chapter mask of the character type (`PvP` or `PvE`).
    fn chapter_mask(&self, model: &PregameModel) -> u8 {
        if self.ctx.is_pvp() {
            model.creation.chapter_mask_pvp
        } else {
            model.creation.chapter_mask_pvm
        }
    }

    /// Builds the three card pages under their page frames: the campaign
    /// cards and their initial pick (chapter `pick + 1`), the profession cards of
    /// that chapter and the description, the sex cards on the context's sex.
    pub(super) fn build_pages(&mut self, tree: &mut Tree, model: &PregameModel) {
        let mask = self.chapter_mask(model);
        let pick = initial_chapter_card(mask);
        self.ctx
            .set_chapter(u8::try_from(pick).map_or(1, |p| p.saturating_add(1)));
        if let Some(page) = self.ids.child(super::code::CHAPTER) {
            self.cards.chapter = Some(add_cards(
                tree,
                page,
                CHAPTER_PARAMS,
                chapter_cards(mask),
                &self.card_frame,
                Some(pick),
            ));
        }
        if let Some(page) = self.ids.child(super::code::PROFESSION) {
            self.cards.description = Some(add_description(tree, page, self.ctx.profession()));
        }
        self.rebuild_professions(tree);
        if let Some(page) = self.ids.child(super::code::SEX) {
            self.cards.sex = Some(add_cards(
                tree,
                page,
                SEX_PARAMS,
                sex_cards(),
                &self.card_frame,
                Some(usize::from(self.ctx.sex())),
            ));
        }
    }

    /// The profession cards of the chosen chapter, rebuilt, on the context's
    /// profession (Assumed on a revisit: the client re-selects the Warrior card
    /// when it rebuilds, and a profession kept across the chapter change would
    /// then show unselected); the description follows.
    fn rebuild_professions(&mut self, tree: &mut Tree) {
        let Some(page) = self.ids.child(super::code::PROFESSION) else {
            return;
        };
        if let Some(old) = self.cards.profession.take() {
            tree.remove(old);
        }
        self.professions = available_professions(&self.ctx);
        let selected = self
            .professions
            .iter()
            .position(|&p| p == self.ctx.profession());
        let id = add_cards(
            tree,
            page,
            profession_params(self.ctx.chapter()),
            profession_cards(&self.professions),
            &self.card_frame,
            selected,
        );
        // Under the description.
        tree.set_layer(id, -1);
        self.cards.profession = Some(id);
        self.update_description(tree);
        if self.ctx.state() == Some(CreateState::Profession) {
            tree.set_key_focus(Some(id));
        }
    }

    fn update_description(&self, tree: &mut Tree) {
        if let Some(id) = self.cards.description
            && let Some(d) = tree.control_mut::<DescriptionBox>(id)
        {
            d.set_profession(self.ctx.profession());
        }
    }

    /// A card page's notify ([`PageOutcome::NotMine`] for any other):
    /// - A pick (`Notify::Selected`): the Campaign page sets the chapter
    ///   (the click, and the profession cards rebuilt); the Profession page
    ///   queues the profession; the Sex page sets the sex.
    /// - A double click (`Notify::Activated`): the page advances, with the
    ///   click, as `StateNext` does.
    pub fn page_event(
        &mut self,
        tree: &mut Tree,
        n: &Notify,
        forms: Option<&UiForms>,
    ) -> PageOutcome {
        let is_card_page =
            |id| [self.cards.chapter, self.cards.profession, self.cards.sex].contains(&Some(id));
        match *n {
            Notify::Selected { id, index } if is_card_page(id) => {
                let index = usize::try_from(index).unwrap_or(usize::MAX);
                // A key can move the ring onto a disabled card (a campaign
                // the account lacks); a press on one is refused, and so is
                // this pick.
                let enabled = tree
                    .control_mut::<ArtCards>(id)
                    .is_some_and(|c| c.select_ref().is_enabled(index));
                if !enabled {
                    return PageOutcome::Handled(None);
                }
                if Some(id) == self.cards.chapter {
                    click(tree, self.frame);
                    let chapter = u8::try_from(index).map_or(1, |c| c.saturating_add(1));
                    self.ctx.set_chapter(chapter);
                    self.rebuild_professions(tree);
                } else if Some(id) == self.cards.profession {
                    if let Some(&p) = self.professions.get(index) {
                        self.ctx.set_profession(p);
                        self.update_description(tree);
                    }
                } else if let Ok(sex) = u8::try_from(index) {
                    self.ctx.set_sex(sex);
                }
                PageOutcome::Handled(None)
            }
            Notify::Activated(id) if is_card_page(id) => {
                click(tree, self.frame);
                let next = self.ctx.state().and_then(CreateState::next);
                PageOutcome::Handled(next.and_then(|s| self.set_state(tree, forms, s)))
            }
            _ => PageOutcome::NotMine,
        }
    }
}

/// What [`CharCreateScreen::page_event`] made of a notify.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageOutcome {
    /// Not a card page's: the screen's own handling follows.
    NotMine,
    /// A card page's, with the event it raised, if any.
    Handled(Option<PregameEvent>),
}

/// Adds the description filling `page` (it draws its own box inside).
pub fn add_description(tree: &mut Tree, page: FrameId, profession: u8) -> FrameId {
    let size = tree.content_size(page);
    let all = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM;
    let id = tree.add_anchored(
        page,
        FrameSpec::new(
            Rect::new(0.0, 0.0, size[0], size[1]),
            Box::new(DescriptionBox::new(profession)),
        ),
        all,
    );
    tree.set_identity(id, Some(1), None);
    tree.set_mouse_enabled(id, false);
    id
}
