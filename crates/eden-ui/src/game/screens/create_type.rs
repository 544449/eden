//! The character-type picker: the screen between character select's Create and the
//! creation screen.
//!
//! | Here | What it is |
//! |---|---|
//! | [`build_create_type`] | the screen's parts, placed by the `CharCreate-PvpPvm` form |
//! | [`CreateTypeScreen::event`] | what a button or a card does |
//!
//! - parts: `Back` (`0x1b`), `Next` (`0x1c`), `Title` (`0x17b`, layer 1), and the card
//!   select (layer −1, text style 9; [`CardSelectParams::TYPE_PICKER`]);
//! - two cards: `fileId 164471` "Roleplaying Character" (`0x17c`) and
//!   `164473` "PvP-Only Character" (`0x17e`), each with UV `(0, 0)–(1, 1)`, enabled iff
//!   its chapter mask is non-zero, the texture greyed when not;
//! - the initial selection is card 1 when there is no `PvE` chapter, else card
//!   0, set only if either mask is non-zero.
//!
//! The form does not place the card select: it fills the whole screen.

use eden_client::ui_forms::UiForms;

use super::super::card_select::{CardSelectParams, RingEvent};
use super::super::forms::plain::PlainForms;
use super::super::forms::{SafeZone, place_form};
use super::super::layout::frame_flags;
use super::super::{FrameId, FrameSpec, Notify, Rect, Tree};
use super::char_create::cards::{ArtCard, ArtCards};
use super::char_create::state_bar::TitleFrame;
use super::char_create::{add_screen_frame, click, nav, nav_button};
use super::{PregameEvent, PregameModel};

/// The form that places the screen's parts.
pub const FORM: &str = "CharCreate-PvpPvm";

/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[CharCreate-PvpPvm] 1024 768
34 . Title:300 .
*
34 . Back:120 Next:120",
);

/// Child codes.
pub mod code {
    /// `Title`.
    pub const TITLE: u32 = 1;
    /// The card select.
    pub const CARDS: u32 = 2;
    /// `Back`.
    pub const BACK: u32 = 3;
    /// `Next`.
    pub const NEXT: u32 = 4;
}

/// `Title`'s text: "Choose your character type".
pub const TITLE_TEXT: u32 = 0x17b;
/// Card 0, "Roleplaying Character".
pub const ART_ROLEPLAY: u32 = 164_471;
/// Card 1, "PvP-Only Character".
pub const ART_PVP: u32 = 164_473;
/// Card 0's text.
pub const ROLEPLAY_TEXT: u32 = 0x17c;
/// Card 1's text.
pub const PVP_TEXT: u32 = 0x17e;

/// The type picker on the tree.
#[derive(Debug)]
pub struct CreateTypeScreen {
    /// The screen's frame.
    pub frame: FrameId,
    /// `Title`.
    pub title: FrameId,
    /// The card select.
    pub cards: FrameId,
    /// `Back`.
    pub back: FrameId,
    /// `Next`.
    pub next: FrameId,
}

/// Builds the screen under `parent` with the model's chapter masks
/// (`model.creation`; the demo's are synthetic, `StoC` 380).
pub fn build_create_type(
    tree: &mut Tree,
    parent: FrameId,
    forms: Option<&UiForms>,
    model: &PregameModel,
) -> CreateTypeScreen {
    let [frame, _, _] = add_screen_frame(tree, parent, "CCreate");
    let add = |tree: &mut Tree, code: u32, name: Option<&'static str>, control| {
        let id = tree.add(
            frame,
            FrameSpec::new(Rect::new(0.0, 0.0, 120.0, 32.0), control),
        );
        tree.set_identity(id, Some(code), name);
        id
    };
    let back = add(
        tree,
        code::BACK,
        Some("Back"),
        nav_button(nav::BACK_TEXT, nav::BACK_STYLE),
    );
    let next = add(
        tree,
        code::NEXT,
        Some("Next"),
        nav_button(nav::NEXT_TEXT, nav::NEXT_STYLE),
    );
    let title = add(
        tree,
        code::TITLE,
        Some("Title"),
        Box::new(TitleFrame::new(TITLE_TEXT)),
    );
    tree.set_layer(title, 1);
    tree.set_mouse_enabled(title, false);
    let masks = [
        model.creation.chapter_mask_pvm,
        model.creation.chapter_mask_pvp,
    ];
    let deck = [(ART_ROLEPLAY, ROLEPLAY_TEXT), (ART_PVP, PVP_TEXT)]
        .into_iter()
        .zip(masks)
        .map(|((art, text), mask)| ArtCard {
            enabled: mask != 0,
            ..ArtCard::new(Some(art), Some(text))
        })
        .collect();
    let mut cards_control = ArtCards::new(CardSelectParams::TYPE_PICKER, deck);
    cards_control
        .select_mut()
        .set_frame_mesh(model.card_frame.clone());
    if masks.iter().any(|&m| m != 0) {
        let first = usize::from(masks[0] == 0);
        cards_control.select(first, false);
    }
    let size = tree.content_size(frame);
    let all = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM;
    let cards = tree.add_anchored(
        frame,
        FrameSpec::new(
            Rect::new(0.0, 0.0, size[0], size[1]),
            Box::new(cards_control),
        ),
        all,
    );
    tree.set_identity(cards, Some(code::CARDS), None);
    tree.set_layer(cards, -1);
    // Next and Back register their keys when built
    // (`char_create::nav_button`).
    tree.set_key_focus(Some(cards));
    let screen = CreateTypeScreen {
        frame,
        title,
        cards,
        back,
        next,
    };
    screen.place(tree, forms);
    screen
}

impl CreateTypeScreen {
    /// The children placement by `CharCreate-PvpPvm`.
    pub fn place(&self, tree: &mut Tree, forms: Option<&UiForms>) {
        let forms = PLAIN.or(forms, FORM);
        // Every control of the form is a child here: it places.
        let _ = place_form(tree, self.frame, forms, FORM, SafeZone::NONE);
    }

    /// The selected card (0 roleplaying, 1 `PvP`).
    pub fn selected(&self, tree: &mut Tree) -> Option<usize> {
        tree.control_mut::<ArtCards>(self.cards)
            .and_then(|c| c.selected())
    }

    /// A notify: `Back` plays the click, disables the screen
    /// and asks to go back; `Next` plays the click and chooses the selected
    /// card; a card's activation (its double click) chooses it silently.
    pub fn event(&mut self, tree: &mut Tree, n: &Notify) -> Option<PregameEvent> {
        let Notify::Activated(id) = *n else {
            return None;
        };
        if id == self.back {
            click(tree, self.frame);
            tree.set_enabled(self.frame, false);
            return Some(PregameEvent::CreateTypeBack);
        }
        if id == self.next {
            click(tree, self.frame);
            return self.chosen(tree);
        }
        if id == self.cards {
            return self.chosen(tree);
        }
        None
    }

    /// Drains the card select's queue (its selections are its own; nothing
    /// reaches the shell until Next).
    pub fn poll(&mut self, tree: &mut Tree) {
        if let Some(c) = tree.control_mut::<ArtCards>(self.cards) {
            let _: Vec<RingEvent> = c.take_events();
        }
    }

    /// The choice for the selection: 1 is a `PvP` character.
    /// No selection (both masks 0) chooses nothing.
    fn chosen(&self, tree: &mut Tree) -> Option<PregameEvent> {
        let index = self.selected(tree)?;
        Some(PregameEvent::CreateTypeChosen { pvp: index == 1 })
    }
}
