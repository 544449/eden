//! The screen built on the tree.

use super::children::{CHILDREN, ChildDef, ChildKind, UNDER_CHILDREN, child_control, code};
use super::dialog::guard_unavailable;
use super::sort::SortOrder;
use super::territory::territory_choice;
use super::{CharSelectIds, CharSelectScreen, NavBar, SORT_LABEL, SORT_LABEL_STYLE, SelectFrame};
use crate::game::layout::frame_flags;
use crate::game::screens::{BACKDROP, PregameModel};
use crate::game::text::{LabelText, LayoutFlags};
use crate::game::viewport::ViewportFrame;
use crate::game::widgets::label::Label;
use crate::game::widgets::store_promo;
use crate::game::{FrameId, FrameSpec, Rect, Resources, TextSource, Tree};
use eden_client::pregame::PregameCharacters;
use eden_client::ui_forms::UiForms;
use std::sync::Arc;

/// Child `d`'s layer; and the territory pick hides `CurrTerritory`
/// with neither a usable preference 4 nor a closest territory
/// ([`territory_choice`] `None`).
fn layer_and_show(tree: &mut Tree, id: FrameId, d: ChildDef, model: &PregameModel) {
    tree.set_layer(id, d.layer);
    let home = model.roster.territory();
    if d.code == code::CURR_TERRITORY
        && territory_choice(home, model.district_territory, model.closest_territory).is_none()
    {
        tree.set_visible(id, false);
    }
    // Shown by `CharSelectScreen::update_char_restrict`.
    if d.code == code::TXT_CHAR_RESTRICT {
        tree.set_visible(id, false);
    }
}

/// The slot a build selects: 0 (the fixture supplies no current
/// character), or none on an empty roster.
pub(super) fn first_slot(roster: &PregameCharacters) -> Option<usize> {
    (!roster.characters().is_empty()).then_some(0)
}

/// Builds the select frame under `parent` (a full-screen frame) and places its
/// children with `forms`' `[UiCharSelect]` (`None`, or a file without it:
/// Eden's plain layout). The ring starts at slot 0 (the fixture supplies
/// no current character) and holds the keyboard focus. The text-sized parts
/// are measured with `res` ([`CharSelectScreen::place_measured`]).
pub fn build_char_select(
    tree: &mut Tree,
    res: &mut Resources,
    parent: FrameId,
    forms: Option<&UiForms>,
    model: &PregameModel,
) -> CharSelectScreen {
    let all = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM;
    let size = tree.content_size(parent);
    let full = Rect::new(0.0, 0.0, size[0], size[1]);
    let select = SelectFrame { sounds: Vec::new() };
    let frame = tree.add_anchored(parent, FrameSpec::new(full, Box::new(select)), all);
    tree.set_identity(frame, None, Some("CharSelectScreen"));
    // `SelectFrame` draws nothing: let the pointer reach what is under it.
    tree.set_mouse_enabled(frame, false);
    // The backdrop scene slot, first, so every UI draw covers it.
    // It is the scene's camera input: where no UI frame is over it, a press, a
    // drag and the wheel reach it.
    let backdrop = tree.add_anchored(
        frame,
        FrameSpec::new(full, Box::new(ViewportFrame::new(BACKDROP, true))),
        all,
    );
    let nav_bar = tree.add_anchored(frame, FrameSpec::new(full, Box::new(NavBar)), all);
    tree.set_mouse_enabled(nav_bar, false);
    // Both stand in for what the client draws under every child (the scene,
    // the frame's own content): below the lowest child layer (`Selector`'s
    // −1).
    tree.set_layer(backdrop, UNDER_CHILDREN);
    tree.set_layer(nav_bar, UNDER_CHILDREN);

    let roster = Arc::clone(&model.roster);
    let mut children = [FrameId(0); CHILDREN.len()];
    let mut sort_label = frame;
    for (slot, d) in children.iter_mut().zip(CHILDREN) {
        if d.code == code::PURCHASE {
            // The store button frame (a static placeholder of a server-driven
            // panel), placed by the form like the rest.
            let [w, h] = store_promo::STORE_PROMO_SIZE;
            let promo = store_promo::build_store_promo(
                tree,
                frame,
                Rect::new(0.0, 0.0, w, h),
                store_promo::XUNLAI_STORAGE,
            );
            *slot = promo.frame;
            continue;
        }
        let (control, native) = child_control(d, model);
        let id = tree.add(
            frame,
            FrameSpec::new(Rect::new(0.0, 0.0, native[0], native[1]), control),
        );
        tree.set_identity(id, (d.code != 0).then_some(d.code), Some(d.name));
        layer_and_show(tree, id, d, model);
        if matches!(d.kind, ChildKind::Text) {
            tree.set_mouse_enabled(id, false);
        }
        *slot = id;
        if d.code == code::SORT {
            // Its label (`0x8d75`), painted with it on layer 2.
            let label = tree.add(
                frame,
                FrameSpec::new(
                    Rect::new(0.0, 0.0, 0.0, 0.0),
                    Box::new(Label::new(
                        LabelText::client(SORT_LABEL),
                        TextSource::Authored(SORT_LABEL),
                        SORT_LABEL_STYLE,
                        0,
                        LayoutFlags(LayoutFlags::RIGHT | LayoutFlags::NO_WRAP),
                    )),
                ),
            );
            tree.set_mouse_enabled(label, false);
            tree.set_layer(label, d.layer);
            sort_label = label;
        }
    }

    let ids = CharSelectIds {
        frame,
        backdrop,
        nav_bar,
        children,
        sort_label,
    };
    let find = |name: &str| ids.child(name).unwrap_or(frame);
    // The Info block takes the pointer over its mode icons only
    // (`InfoBlock::hit_test`) and lets it through everywhere else.
    if let Some(info) = ids.child("Info") {
        tree.set_mouse_enabled(info, true);
    }
    let mut screen = CharSelectScreen {
        frame,
        ring: find("Selector"),
        play: find("Play"),
        ids,
        roster,
        capacity: model.capacity,
        restrictions: model.restrictions,
        store_hidden: false,
        selected: None,
        current: first_slot(&model.roster),
        delete: None,
        guard: guard_unavailable,
        sort: SortOrder::default(),
        slot_order: model.slot_order.clone(),
        caption_buttons: false,
    };
    screen.order_cards(tree);
    // Measured now: strings resident from an earlier screen or page land no
    // `TextLanded`, so nothing else would re-place this build.
    screen.place_measured(tree, res, forms);
    screen.select(tree, first_slot(&screen.roster));
    screen.size_info_measured(tree, res);
    screen.focus_ring(tree);
    // OURS: Enter, and Space with nothing typing, press Play as the
    // P mnemonic does; the client's Play is no default button. Not while the
    // delete dialog is up.
    tree.set_default_button(screen.frame, Some(screen.play));
    // The screen fades in from 0 over 0.25 s. Its UI children, not the frame:
    // Eden hangs the backdrop scene's viewport slot under the screen's frame (the
    // client's scene is not under it), and a frame at alpha 0 draws no viewport,
    // so the scene went black.
    fade_in(tree, screen.frame, backdrop);
    screen
}

/// [`build_char_select`]'s fade-in, on every child
/// of `frame` but the backdrop.
fn fade_in(tree: &mut Tree, frame: FrameId, backdrop: FrameId) {
    for child in tree.children(frame).to_vec() {
        if child != backdrop {
            tree.fade(
                child,
                0.0,
                1.0,
                SCREEN_FADE,
                crate::game::tree::FADE_FROM_SOURCE,
            );
        }
    }
}

/// The character select screen's fade-in on create, seconds.
pub const SCREEN_FADE: f32 = 0.25;
